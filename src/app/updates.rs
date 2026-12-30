#[cfg(all(windows, target_arch = "x86_64"))]
mod install;
use super::*;
use semver::Version;
use serde::Deserialize;

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const RELEASES: &str = "https://github.com/cantwalkwontrun/GenBrot/releases";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    size: u64,
    #[cfg(all(windows, target_arch = "x86_64"))]
    digest: Option<String>,
}

struct Update {
    version: Version,
    notes: String,
    zip: Option<String>,
    #[cfg(all(windows, target_arch = "x86_64"))]
    package: Option<install::Package>,
}

fn select(releases: Vec<Release>, running: &Version) -> Option<Update> {
    releases
        .into_iter()
        .filter_map(|release| {
            let version = Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
            if release.draft
                || !version.build.is_empty()
                || (running.pre.is_empty() && (release.prerelease || !version.pre.is_empty()))
                || version.cmp_precedence(running).is_le()
            {
                return None;
            }
            let name = format!("GenBrot-{version}-windows-x64.zip");
            let asset = release
                .assets
                .iter()
                .find(|a| a.name == name && a.state == "uploaded" && a.size > 0);
            let zip = asset.map(|_| format!("{RELEASES}/download/v{version}/{name}"));
            Some(Update {
                #[cfg(all(windows, target_arch = "x86_64"))]
                package: asset.and_then(|a| install::Package::new(a, zip.as_deref()?, &version)),
                version,
                notes: release.body.unwrap_or_default(),
                zip,
            })
        })
        .max_by(|a, b| a.version.cmp_precedence(&b.version))
}

fn fetch(running: &Version) -> Result<Option<Update>, Box<dyn std::error::Error>> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(12)))
        .https_only(true)
        .build();
    let mut response = ureq::Agent::new_with_config(config)
        .get("https://api.github.com/repos/cantwalkwontrun/GenBrot/releases?per_page=100")
        .header("User-Agent", "GenBrot")
        .call()?;
    let bytes = response
        .body_mut()
        .with_config()
        .limit(5_000_000)
        .read_to_vec()?;
    Ok(select(serde_json::from_slice(&bytes)?, running))
}

type ResultMessage = Result<Option<Update>, ()>;

#[derive(Default)]
pub(super) struct Updates {
    pub open: bool,
    #[cfg(all(windows, target_arch = "x86_64"))]
    installer: install::Installer,
    notify: bool,
    pending: Option<mpsc::Receiver<ResultMessage>>,
    result: Option<ResultMessage>,
}

impl Updates {
    pub fn init(&mut self) {
        #[cfg(all(windows, target_arch = "x86_64"))]
        {
            self.installer.original = std::env::current_exe()
                .ok()
                .and_then(|p| same_file::Handle::from_path(p).ok());
        }
    }
    pub fn start(&mut self, ctx: &egui::Context, manual: bool) {
        self.open = manual;
        self.notify = !manual;
        if self.pending.is_some() {
            return;
        }
        #[cfg(all(windows, target_arch = "x86_64"))]
        if manual && self.installer.action() == Action::Install {
            return;
        }
        #[cfg(all(windows, target_arch = "x86_64"))]
        self.installer.reset();
        self.result = None;
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        self.pending = Some(rx);
        if std::thread::Builder::new()
            .name("GenBrot updates".into())
            .spawn(move || {
                let result = fetch(&Version::parse(CURRENT).unwrap()).map_err(|_| ());
                let _ = tx.send(result);
                ctx.request_repaint();
            })
            .is_err()
        {
            self.pending = None;
            self.result = Some(Err(()));
        }
    }

    pub fn poll(&mut self) {
        #[cfg(all(windows, target_arch = "x86_64"))]
        self.installer.poll();
        let Some(rx) = &self.pending else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(()),
        };
        self.open |= self.notify && matches!(result, Ok(Some(_)));
        self.result = Some(result);
        self.pending = None;
    }
}

fn notes(ui: &mut egui::Ui, body: &str, accent: Color32) {
    if body.trim().is_empty() {
        ui.label("See the release on GitHub for details.");
    }
    for line in body.lines().map(str::trim) {
        if line.is_empty() {
            ui.add_space(6.);
            continue;
        }
        let heading = line.starts_with('#');
        let text = line
            .trim_start_matches('#')
            .trim()
            .replace("**", "")
            .replace('`', "");
        let text = text
            .strip_prefix("- ")
            .map_or_else(|| text.clone(), |s| format!("• {s}"));
        let text = RichText::new(text).size(15.);
        ui.add(
            egui::Label::new(if heading {
                text.strong().color(accent)
            } else {
                text
            })
            .wrap(),
        );
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    None,
    Close,
    Retry,
    Manual,
    #[cfg(all(windows, target_arch = "x86_64"))]
    Download,
    #[cfg(all(windows, target_arch = "x86_64"))]
    Waiting,
    #[cfg(all(windows, target_arch = "x86_64"))]
    Install,
}

impl Studio {
    pub(super) fn show_updates(&mut self, ctx: &egui::Context) {
        if !self.updates.open {
            return;
        }
        let accent = self.appearance.theme.accent();
        let modal = self
            .themed_modal(ctx, "genbrot-updates")
            .show(ctx, |ui| self.update_card(ui, accent));
        let action = if modal.should_close() {
            Action::Close
        } else {
            modal.inner
        };
        match action {
            Action::None => (),
            Action::Retry => self.updates.start(ctx, true),
            Action::Close | Action::Manual => {
                if action == Action::Manual
                    && let Some(Ok(Some(u))) = &self.updates.result
                {
                    ctx.open_url(egui::OpenUrl::new_tab(format!(
                        "{RELEASES}/tag/v{}",
                        u.version
                    )));
                }
                self.updates.open = false;
                self.updates.notify = false;
                #[cfg(all(windows, target_arch = "x86_64"))]
                if self.updates.installer.action() != Action::Install {
                    self.updates.installer.reset();
                }
            }
            #[cfg(all(windows, target_arch = "x86_64"))]
            Action::Waiting => (),
            #[cfg(all(windows, target_arch = "x86_64"))]
            Action::Download => {
                if let Some(Ok(Some(u))) = &self.updates.result
                    && let Some(package) = &u.package
                {
                    self.updates.installer.start(package.clone(), ctx.clone());
                }
            }
            #[cfg(all(windows, target_arch = "x86_64"))]
            Action::Install => {
                if let Some(message) = self.install_blocker() {
                    self.updates.installer.error = Some(message.into());
                    return;
                }
                self.project_files.flush();
                match self.updates.installer.install() {
                    Ok(()) => {
                        self.closing = true;
                        self.updates.open = false;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    Err(error) => self.updates.installer.error = Some(error),
                }
            }
        }
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn install_blocker(&self) -> Option<&'static str> {
        if self.has_exports() || self.png_worker.is_some() {
            Some("Finish your exports before restarting GenBrot.")
        } else if self.coordinate_dirty || self.project_files.is_dirty(&self.project_snapshot()) {
            Some(
                "Choose Later and save your project. Return to Check for updates to restart GenBrot.",
            )
        } else {
            None
        }
    }

    fn update_card(&self, ui: &mut egui::Ui, accent: Color32) -> Action {
        let mut action = Action::None;
        ui.set_width(510.);
        let update = match &self.updates.result {
            Some(Ok(Some(update))) => Some(update),
            _ => None,
        };
        ui.horizontal(|ui| {
            let logo = brand_icon(ui, 54.);
            if update.is_some() {
                let c = logo.rect.right_bottom() - egui::vec2(6., 6.);
                let ink = ui.visuals().window_fill;
                ui.painter().circle_filled(c, 12., ink);
                ui.painter().circle_filled(c, 10., accent);
                let tip = c - egui::vec2(0., 5.);
                let stroke = egui::Stroke::new(1.8, ink);
                ui.painter()
                    .line_segment([tip, c + egui::vec2(0., 5.)], stroke);
                for dx in [-5., 5.] {
                    ui.painter()
                        .line_segment([tip, tip + egui::vec2(dx, 5.)], stroke);
                }
            }
            ui.add_space(8.);
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(if update.is_some() {
                        "What’s new"
                    } else {
                        "GenBrot updates"
                    })
                    .heading()
                    .size(25.)
                    .color(ui.visuals().text_color()),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("v{CURRENT} installed"));
                    if let Some(u) = update {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(16., 16.), Sense::hover());
                        let centre = rect.center();
                        let stroke = egui::Stroke::new(1.4, ui.visuals().text_color());
                        let tip = centre + egui::vec2(6., 0.);
                        ui.painter()
                            .line_segment([centre - egui::vec2(6., 0.), tip], stroke);
                        for y in [-4., 4.] {
                            ui.painter()
                                .line_segment([tip, tip + egui::vec2(-4., y)], stroke);
                        }
                        ui.label(
                            RichText::new(format!("v{} available", u.version))
                                .strong()
                                .color(accent),
                        );
                    }
                });
            });
        });
        ui.add_space(14.);
        let (primary, label, info) = match update {
            #[cfg(all(windows, target_arch = "x86_64"))]
            Some(u) if u.package.is_some() => {
                let installer = &self.updates.installer;
                let state = installer.action();
                let (label, message) = match state {
                    Action::Waiting if installer.discarding() => (
                        "Please wait…",
                        "Finishing the previous download. Its contents will be discarded.",
                    ),
                    Action::Waiting => (
                        "Downloading…",
                        "Downloading and verifying the Windows package. Choose Later to discard this download.",
                    ),
                    Action::Install => (
                        "Install and restart",
                        self.install_blocker().unwrap_or(
                            "SHA-256 verified. GenBrot will restart and keep the previous executable as a backup.",
                        ),
                    ),
                    _ => (
                        "Download update",
                        "This build is unsigned. GenBrot will verify its SHA-256 against GitHub and ask before restarting.",
                    ),
                };
                (state, label, installer.error.as_deref().unwrap_or(message))
            }
            _ => (
                Action::Manual,
                "View release",
                "Automatic installation is unavailable for this release. Visit GitHub for the available downloads.",
            ),
        };
        match &self.updates.result {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Checking GitHub for new releases…");
                });
            }
            Some(Err(())) => {
                ui.label(
                    "Couldn’t check for updates. Try again later or browse releases on GitHub.",
                );
                ui.hyperlink_to("Browse releases", RELEASES);
            }
            Some(Ok(None)) => {
                ui.label("You’re up to date.");
            }
            Some(Ok(Some(u))) => {
                egui::ScrollArea::vertical()
                    .id_salt(&u.version)
                    .max_height(195.)
                    .show(ui, |ui| {
                        notes(ui, &u.notes, accent);
                    });
                ui.add_space(10.);
                ui.separator();
                ui.add_space(6.);
                egui::Frame::new()
                    .fill(ui.visuals().window_fill.lerp_to_gamma(accent, 0.055))
                    .corner_radius(10)
                    .inner_margin(10)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal_top(|ui| {
                            ui.add(
                                egui::Button::new(Mark::Info.icon())
                                    .frame(false)
                                    .sense(Sense::hover()),
                            );
                            ui.add(egui::Label::new(info).wrap());
                        });
                    });
            }
        }
        ui.add_space(14.);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(u) = update {
                #[cfg(all(windows, target_arch = "x86_64"))]
                let enabled = primary != Action::Waiting
                    && (primary != Action::Install || self.install_blocker().is_none());
                #[cfg(not(all(windows, target_arch = "x86_64")))]
                let enabled = true;
                ui.add_enabled_ui(enabled, |ui| {
                    let ink = Color32::from_rgb(16, 17, 26);
                    ui.visuals_mut().override_text_color = Some(ink);
                    let widgets = &mut ui.visuals_mut().widgets;
                    for style in [
                        &mut widgets.inactive,
                        &mut widgets.hovered,
                        &mut widgets.active,
                    ] {
                        style.fg_stroke.color = ink;
                    }
                    if ui
                        .add_sized(
                            [174., 36.],
                            egui::Button::new((
                                Mark::Download.icon(),
                                RichText::new(label).color(ink),
                            ))
                            .fill(accent)
                            .corner_radius(20),
                        )
                        .clicked()
                    {
                        action = primary;
                    }
                });
                if ui
                    .add_sized([72., 36.], egui::Button::new("Later").corner_radius(18))
                    .clicked()
                {
                    action = Action::Close;
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.hyperlink_to("Release notes", format!("{RELEASES}/tag/v{}", u.version));
                    ui.add_space(6.);
                    if let Some(zip) = &u.zip {
                        ui.hyperlink_to("Save ZIP", zip);
                    }
                });
            } else {
                if matches!(self.updates.result, Some(Err(()))) && ui.button("Try again").clicked()
                {
                    action = Action::Retry;
                }
                if ui.button("Close").clicked() {
                    action = Action::Close;
                }
            }
        });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            draft: false,
            prerelease: tag.contains('-'),
            body: Some("### Camera controls\n\n- **Smooth** zoom\n".repeat(50)),
            assets: vec![Asset {
                name: format!("GenBrot-{}-windows-x64.zip", &tag[1..]),
                state: "uploaded".into(),
                size: 100,
                #[cfg(all(windows, target_arch = "x86_64"))]
                digest: Some(format!("sha256:{}", "a".repeat(64))),
            }],
        }
    }

    #[test]
    fn channels_and_numeric_preview_order() {
        let mut draft = release("v1.0.0");
        draft.draft = true;
        let list = vec![
            draft,
            release("v0.6.0-preview.10"),
            release("v0.6.0-preview.9"),
            release("v0.5.0"),
            release("vbad/tag"),
        ];
        let found = select(list, &Version::parse("0.6.0-preview.9").unwrap()).unwrap();
        assert_eq!(
            found.zip.unwrap(),
            format!(
                "{RELEASES}/download/v0.6.0-preview.10/GenBrot-0.6.0-preview.10-windows-x64.zip"
            )
        );
        assert!(
            select(
                vec![release("v0.6.0-preview.10"), release("v0.5.0")],
                &Version::new(0, 5, 0)
            )
            .is_none()
        );
        let mut stable = release("v0.6.0");
        stable.assets.clear();
        assert!(select(vec![stable], &found.version).unwrap().zip.is_none());
    }

    #[test]
    fn background_checks_only_prompt_for_upgrades() {
        for result in [
            Err(()),
            Ok(None),
            Ok(select(vec![release("v1.0.0")], &Version::new(0, 5, 0))),
        ] {
            let expected = matches!(result, Ok(Some(_)));
            let (tx, rx) = mpsc::channel();
            let mut state = Updates {
                notify: true,
                pending: Some(rx),
                ..Default::default()
            };
            tx.send(result).unwrap();
            state.poll();
            assert_eq!(state.open, expected);
        }
    }

    #[test]
    fn long_notes_keep_actions_visible_and_later_dismisses() {
        let ctx = egui::Context::default();
        let mut studio = Studio::with_context(&ctx);
        studio.updates.open = true;
        studio.updates.result = Some(Ok(select(vec![release("v1.0.0")], &Version::new(0, 5, 0))));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(850., 600.));
        let mut draw = |events| {
            headless(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |_| studio.show_updates(&ctx),
            )
        };
        for _ in 0..3 {
            let _ = draw(vec![]);
        }
        let frame = draw(vec![]);
        let centre = |label: &str| {
            frame
                .shapes
                .iter()
                .find_map(|item| match &item.shape {
                    egui::Shape::Text(t) if t.galley.job.text == label => {
                        let rect = t.galley.rect.translate(t.pos.to_vec2());
                        assert!(screen.contains_rect(rect), "{label} {rect:?}");
                        Some(rect.center())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {label}"))
        };
        centre("What’s new");
        centre("v1.0.0 available");
        centre(if cfg!(all(windows, target_arch = "x86_64")) {
            "Download update"
        } else {
            "View release"
        });
        let pos = centre("Later");
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let output = draw(vec![
            egui::Event::PointerMoved(pos),
            button(true),
            button(false),
        ]);
        assert!(!studio.updates.open);
        assert!(
            !output
                .platform_output
                .commands
                .iter()
                .any(|c| matches!(c, egui::OutputCommand::OpenUrl(_)))
        );
    }

    #[test]
    #[ignore = "contacts the public GitHub releases API"]
    fn live_release_feed() {
        let update = fetch(&Version::parse("0.6.0-preview.8").unwrap())
            .unwrap()
            .unwrap();
        println!("Latest release {} {:?}", update.version, update.zip);
        assert!(!update.notes.is_empty());
    }
}
