use super::*;
use std::path::PathBuf;

pub(super) enum Departure {
    Close,
    Open(PathBuf, bool),
    Preset(usize),
    DeletePreset(usize),
}

pub(super) struct Prompt {
    action: Departure,
    dirty: bool,
    error: Option<String>,
}

#[derive(Clone, Copy)]
pub(super) enum Decision {
    Save,
    Discard,
    Cancel,
}

pub(super) fn brand_icon(ui: &mut egui::Ui, side: f32) -> egui::Response {
    brand_image(ui, side, false)
}

pub(super) fn brand_image(ui: &mut egui::Ui, height: f32, wordmark: bool) -> egui::Response {
    let large = height * ui.ctx().pixels_per_point() > 56.;
    let id = egui::Id::unique(("genbrot-silk", wordmark, large));
    let texture = ui
        .ctx()
        .data_mut(|d| d.get_temp::<TextureHandle>(id))
        .unwrap_or_else(|| {
            let bytes: &[u8] = match (wordmark, large) {
                (true, true) => include_bytes!("../../assets/genbrot-about.png"),
                (true, false) => include_bytes!("../../assets/genbrot-logo.png"),
                (false, true) => include_bytes!("../../assets/genbrot.png"),
                (false, false) => include_bytes!("../../assets/genbrot-ui.png"),
            };
            let data = eframe::icon_data::from_png_bytes(bytes).expect("embedded Silk artwork");
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [data.width as usize, data.height as usize],
                &data.rgba,
            );
            let texture = ui
                .ctx()
                .load_texture("GenBrot Silk", image, TextureOptions::LINEAR);
            ui.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
            texture
        });
    let size = texture.resolution_vec2();
    ui.add(egui::Image::new((texture.id(), size * (height / size.y))).alt_text("GenBrot"))
}

impl Studio {
    pub(super) fn show_about(&mut self, ctx: &egui::Context) {
        let modal = self.themed_modal(ctx, "about-genbrot").show(ctx, |ui| {
            ui.set_width(314.);
            ui.vertical_centered(|ui| {
                brand_image(ui, 84., true);
                ui.label(concat!("GenBrot v", env!("CARGO_PKG_VERSION")));
                ui.small("Fractal explorer and animation studio");
                ui.add_space(12.);
                ui.small("02A Silk · MIT licence");
                ui.add_space(10.);
                ui.button("Close").clicked()
            })
            .inner
        });
        if modal.inner || modal.should_close() {
            self.about_open = false;
        }
    }

    pub(super) fn handle_close(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.closing {
            return;
        }
        if !self.confirm_change(Departure::Close) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.was_minimized {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            }
            ctx.request_repaint();
        }
    }

    pub(super) fn confirm_change(&mut self, action: Departure) -> bool {
        if self.prompt.is_some() {
            return false;
        }
        let deleting = matches!(action, Departure::DeletePreset(_));
        let dirty = !deleting
            && (self.coordinate_dirty || self.project_files.is_dirty(&self.project_snapshot()));
        if !(deleting || dirty || matches!(action, Departure::Close) && self.has_exports()) {
            return true;
        }
        self.timeline.pause();
        self.stop_navigation();
        self.prompt = Some(Prompt {
            action,
            dirty,
            error: None,
        });
        false
    }

    pub(super) fn resolve_prompt(&mut self, ctx: &egui::Context, decision: Decision) {
        let Some(mut prompt) = self.prompt.take() else {
            return;
        };
        match decision {
            Decision::Cancel => return,
            Decision::Save => {
                self.project_files.status.clear();
                if !self.save_project(false) {
                    prompt.error = (!self.project_files.status.is_empty())
                        .then(|| self.project_files.status.clone());
                    self.prompt = Some(prompt);
                    return;
                }
            }
            Decision::Discard => {}
        }
        match prompt.action {
            Departure::Close => {
                self.closing = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Departure::Open(path, recovery) => self.read_project(path, recovery),
            Departure::Preset(index) => self.apply_user_preset(index),
            Departure::DeletePreset(index) => self.delete_user_preset(index),
        }
    }

    pub(super) fn themed_modal(&self, ctx: &egui::Context, id: &'static str) -> egui::Modal {
        let accent = self.appearance.theme.accent();
        let surface = ctx.global_style().visuals.window_fill;
        let frame = egui::Frame::popup(&ctx.global_style())
            .fill(surface)
            .stroke(egui::Stroke::new(1., accent.gamma_multiply(0.52)))
            .corner_radius(14)
            .inner_margin(22);
        egui::Modal::new(egui::Id::unique(id))
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(168))
    }

    pub(super) fn show_prompt(&mut self, ctx: &egui::Context) {
        let Some(prompt) = self.prompt.as_ref() else {
            return;
        };
        let accent = self.appearance.theme.accent();
        let surface = ctx.global_style().visuals.window_fill;
        let modal = self.themed_modal(ctx, "unsaved-project").show(ctx, |ui| {
            ui.set_width(380.);
            ui.horizontal(|ui| {
                brand_icon(ui, 30.);
                ui.label(RichText::new("GenBrot").heading().size(19.).color(accent));
            });
            ui.add_space(7.);
            let stopping = matches!(prompt.action, Departure::Close) && self.has_exports();
            let deleting = matches!(prompt.action, Departure::DeletePreset(_));
            if let Departure::DeletePreset(index) = prompt.action {
                ui.heading("Delete saved preset?");
                if let Some(preset) = self.user_presets.get(index) {
                    ui.label(format!(
                        "Remove “{}” from your preset library? This cannot be undone.",
                        preset.name
                    ));
                }
            } else if prompt.dirty {
                ui.heading("Save your changes?");
                let file = self
                    .project_files
                    .path
                    .as_deref()
                    .and_then(|p| p.file_name())
                    .and_then(|name| name.to_str())
                    .unwrap_or("Untitled project");
                let action = match prompt.action {
                    Departure::Close => "closing GenBrot",
                    Departure::Open(_, _) => "opening another project",
                    Departure::Preset(_) => "loading the preset",
                    Departure::DeletePreset(_) => unreachable!(),
                };
                ui.label(format!("Save changes to “{file}” before {action}?"));
            } else {
                ui.heading(if stopping {
                    "Stop export and close?"
                } else {
                    "Close GenBrot?"
                });
            }
            if stopping {
                ui.colored_label(
                    accent,
                    "Closing GenBrot stops any active export and clears waiting jobs.",
                );
            }
            if let Some(error) = &prompt.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.add_space(10.);
            ui.separator();
            ui.add_space(4.);
            let mut decision = None;
            ui.horizontal(|ui| {
                let size = egui::vec2(110., 33.);
                if ui.add_sized(size, egui::Button::new("Cancel")).clicked() {
                    decision = Some(Decision::Cancel);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if prompt.dirty
                        && ui
                            .add_sized(
                                size,
                                egui::Button::new(RichText::new("Save").strong().color(surface))
                                    .fill(accent),
                            )
                            .clicked()
                    {
                        decision = Some(Decision::Save);
                    }
                    let label = if deleting {
                        "Delete"
                    } else if prompt.dirty {
                        "Discard"
                    } else if stopping {
                        "Stop and close"
                    } else {
                        "Close"
                    };
                    if ui.add_sized(size, egui::Button::new(label)).clicked() {
                        decision = Some(Decision::Discard);
                    }
                });
            });
            decision
        });
        if modal.should_close() {
            self.resolve_prompt(ctx, Decision::Cancel);
        } else if let Some(decision) = modal.inner {
            self.resolve_prompt(ctx, decision);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(
        ctx: &egui::Context,
        app: &mut Studio,
        close: bool,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(850., 600.),
            )),
            events,
            ..Default::default()
        };
        if close {
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .events
                .push(egui::ViewportEvent::Close);
        }
        headless(ctx, input, |_| {
            app.handle_close(ctx);
            app.show_prompt(ctx);
        })
    }

    #[test]
    fn close_intercepts_dirty_project_escape_cancels_and_discard_closes_once() {
        let ctx = egui::Context::default();
        let mut app = Studio::with_context(&ctx);
        app.iterations = 811;
        let first = draw(&ctx, &mut app, true, vec![]);
        let cancelled = |result: &egui::FullOutput| {
            result.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::CancelClose)
        };
        assert!(cancelled(&first));
        let output = draw(&ctx, &mut app, false, vec![]);
        let mut discard = None;
        for label in ["GenBrot", "Save your changes?", "Save", "Cancel", "Discard"] {
            let text = output
                .shapes
                .iter()
                .find_map(|item| match &item.shape {
                    egui::Shape::Text(text) if text.galley.job.text == label => Some(text),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {label}"));
            let rect = text.galley.rect.translate(text.pos.to_vec2());
            assert!(
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(850., 600.))
                    .contains_rect(rect)
            );
            if label == "Discard" {
                discard = Some(rect.center());
            }
        }
        let _ = draw(
            &ctx,
            &mut app,
            false,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
        );
        assert!(app.prompt.is_none() && !app.closing);
        assert_eq!(app.iterations, 811);
        let _ = draw(&ctx, &mut app, true, vec![]);
        let pos = discard.unwrap();
        let click = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let _ = draw(
            &ctx,
            &mut app,
            false,
            vec![egui::Event::PointerMoved(pos), click(true)],
        );
        let result = draw(&ctx, &mut app, false, vec![click(false)]);
        assert!(
            result.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::Close)
        );
        assert!(app.closing && app.prompt.is_none());
        assert!(!cancelled(&draw(&ctx, &mut app, true, vec![])));
    }

    #[test]
    fn invalid_coordinates_block_save_and_never_continue_through_failed_prompt() {
        let ctx = egui::Context::default();
        let mut app = Studio::with_context(&ctx);
        app.coordinate_re = "unfinished".into();
        app.coordinate_dirty = true;
        assert!(!app.confirm_change(Departure::Close));
        app.resolve_prompt(&ctx, Decision::Save);
        assert!(
            app.prompt
                .as_ref()
                .unwrap()
                .error
                .as_deref()
                .unwrap()
                .contains("coordinate")
        );
        assert!(!app.closing);
        app.resolve_prompt(&ctx, Decision::Cancel);
        assert!(app.prompt.is_none());
        assert_eq!(app.coordinate_re, "unfinished");
    }

    #[test]
    fn closing_a_clean_project_warns_if_an_export_is_running() {
        let ctx = egui::Context::default();
        let mut app = Studio::with_context(&ctx);
        assert!(app.confirm_change(Departure::Close));
        let (_, receiver) = mpsc::channel();
        app.active_video = Some(ActiveVideo {
            worker: std::thread::spawn(|| {}),
            receiver,
            control: Arc::new(VideoControl::new()),
            resumable: false,
            job: VideoJob::Export,
        });
        assert!(!app.confirm_change(Departure::Close));
        assert!(!app.prompt.as_ref().unwrap().dirty);
        app.resolve_prompt(&ctx, Decision::Cancel);
        assert!(!app.closing && app.active_video.is_some());
    }
}
