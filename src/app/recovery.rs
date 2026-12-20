//! Read autosaves off the UI thread. Never load their FFmpeg path or modify the originals.
use super::*;
use std::path::PathBuf;

const PAGE: usize = 8;
struct Item {
    path: PathBuf,
    name: String,
    modified: String,
    thumbnail: Result<TextureHandle, String>,
}
pub(super) struct Browser {
    folder: PathBuf,
    page: usize,
    items: Vec<Item>,
    receiver: mpsc::Receiver<Result<Item, String>>,
    generation: Arc<AtomicU64>,
    done: bool,
    error: String,
}
impl Drop for Browser {
    fn drop(&mut self) {
        self.generation.store(0, Ordering::Relaxed);
    }
}

fn timestamp(time: SystemTime) -> String {
    let Ok(elapsed) = time.duration_since(UNIX_EPOCH) else {
        return "Unknown date".into();
    };
    let secs = elapsed.as_secs();
    let mut days = secs / 86400;
    let mut year = 1970 + 400 * (days / 146097);
    days %= 146097;
    let leap = |y: u64| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    while days >= 365 + u64::from(leap(year)) {
        days -= 365 + u64::from(leap(year));
        year += 1;
    }
    let mut month = 1;
    for n in [
        31,
        28 + u64::from(leap(year)),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ] {
        if days < n {
            break;
        }
        days -= n;
        month += 1;
    }
    format!(
        "{year}-{month:02}-{:02}  {:02}:{:02}:{:02} UTC",
        days + 1,
        secs / 3600 % 24,
        secs / 60 % 60,
        secs % 60
    )
}

fn thumbnail(mut project: Project, generation: &AtomicU64) -> Result<egui::ColorImage, String> {
    if project.timeline_preview {
        let live = project.scene.view()?;
        let start = project
            .camera_start
            .get_or_insert_with(|| SavedView::from(&live))
            .view()?;
        if project.camera_end.is_none() {
            let mut end = start;
            end.zoom = (end.zoom + project.video.zoom_change).clamp(
                0.,
                if project.custom_formula {
                    MAX_FORMULA_ZOOM
                } else {
                    MAX_ZOOM
                },
            );
            project.camera_end = Some(SavedView::from(&end));
        }
        let q = project.checkpoint_request()?;
        let frame = q.timing().frame(project.playhead);
        let aspect = q.options.width as f64 / q.options.height as f64;
        let w = (72. * aspect).round().clamp(1., 128.) as usize;
        let h = (128. / aspect).round().clamp(1., 72.) as usize;
        let render = |at| -> Result<Vec<u8>, String> {
            let mut job = q.frame_request(at);
            job.camera_aspect = Some(aspect);
            job.width = w;
            job.height = h;
            job.samples = 1;
            job.max_iterations = if project.video_follow_live {
                project.scene.iterations
            } else {
                q.options.iterations
            }
            .min(384);
            job.check_precision()?;
            let image =
                fractal::render_on(Backend::Cpu, &job, generation, true).ok_or("Unavailable")?;
            Ok(fractal::colourise(&image, &q.frame_colours(at)))
        };
        let sample = q.options.sample(frame);
        let mut pixels = render(sample.position)?;
        let blend = sample.blend;
        if sample.transition() {
            video::blend(
                &mut pixels,
                &render(crate::timeline::Position::START)?,
                blend,
            );
        }
        return Ok(egui::ColorImage::from_rgba_unmultiplied([w, h], &pixels));
    }
    let formula = if project.custom_formula {
        let program = project.formula_draft.compile()?;
        Some(project.formula_draft.snapshot(&program))
    } else {
        None
    };
    let job = RenderRequest {
        view: project
            .scene
            .view()?
            .with_camera(&project.scene.colours.camera),
        formula,
        generation: 1,
        width: 128,
        height: 72,
        samples: 1,
        max_iterations: project.scene.iterations.min(384),
        camera_aspect: None,
    };
    job.check_precision()?;
    let image = fractal::render_on(Backend::Cpu, &job, generation, true).ok_or("Unavailable")?;
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [128, 72],
        &fractal::colourise(&image, &project.scene.colours),
    ))
}

impl Browser {
    pub fn new(folder: PathBuf, page: usize, ctx: &egui::Context) -> Self {
        let (send, receiver) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(1));
        let stop = generation.clone();
        let dir = folder.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let entries = match std::fs::read_dir(dir) {
                Ok(entries) => entries,
                Err(e) => {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        let _ = send.send(Err(e.to_string()));
                    }
                    ctx.request_repaint();
                    return;
                }
            };
            let mut paths = entries
                .flatten()
                .filter_map(|e| {
                    let path = e.path();
                    (path.extension()?.eq_ignore_ascii_case("mandelbrot")
                        && e.file_type().ok()?.is_file())
                    .then(|| {
                        (
                            e.metadata()
                                .and_then(|m| m.modified())
                                .unwrap_or(UNIX_EPOCH),
                            path,
                        )
                    })
                })
                .collect::<Vec<_>>();
            paths.sort_unstable_by(|a, b| b.cmp(a));
            for (modified, path) in paths.into_iter().skip(page * PAGE).take(PAGE + 1) {
                if stop.load(Ordering::Relaxed) == 0 {
                    break;
                }
                let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                let name = stem.rsplitn(3, '-').nth(2).unwrap_or(&stem).to_owned();
                let mut modified = timestamp(modified);
                let thumbnail = Project::read(&path)
                    .and_then(|project| {
                        modified.push_str(&format!(" · Format {}", project.version));
                        thumbnail(project, &stop)
                    })
                    .map(|image| {
                        ctx.load_texture("Recovery preview", image, TextureOptions::LINEAR)
                    });
                if send
                    .send(Ok(Item {
                        path,
                        name,
                        modified,
                        thumbnail,
                    }))
                    .is_err()
                {
                    break;
                }
                ctx.request_repaint();
            }
            ctx.request_repaint();
        });
        Self {
            folder,
            page,
            receiver,
            generation,
            items: Vec::new(),
            done: false,
            error: String::new(),
        }
    }
}

impl Studio {
    pub(super) fn show_recovery(&mut self, ctx: &egui::Context) {
        let Some(browser) = &mut self.recovery_browser else {
            return;
        };
        loop {
            match browser.receiver.try_recv() {
                Ok(Ok(item)) => browser.items.push(item),
                Ok(Err(error)) => browser.error = error,
                Err(mpsc::TryRecvError::Disconnected) => {
                    browser.done = true;
                    break;
                }
                Err(_) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    break;
                }
            }
        }
        let mut open = true;
        let mut selected = None;
        let mut page = None;
        egui::Window::new("Recover autosave")
            .open(&mut open)
            .default_size([540., 480.])
            .vscroll(true)
            .show(ctx, |ui| {
                ui.small("Approximate scene previews · Open a copy and use Save As to keep it.");
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(browser.page > 0, egui::Button::new("Newer"))
                        .clicked()
                    {
                        page = browser.page.checked_sub(1);
                    }
                    ui.label(format!("Page {}", browser.page + 1));
                    if ui
                        .add_enabled(browser.items.len() > PAGE, egui::Button::new("Older"))
                        .clicked()
                    {
                        page = Some(browser.page + 1);
                    }
                    if ui.button("Refresh").clicked() {
                        page = Some(0);
                    }
                    if !browser.done {
                        ui.spinner();
                    }
                });
                if !browser.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &browser.error);
                } else if browser.done && browser.items.is_empty() {
                    ui.label("No autosaves here yet.");
                }
                for item in browser.items.iter().take(PAGE) {
                    ui.separator();
                    ui.horizontal(|ui| {
                        match &item.thumbnail {
                            Ok(image) => {
                                ui.image((image.id(), image.resolution_vec2()));
                            }
                            Err(e) => {
                                ui.small("No preview").on_hover_text(e);
                            }
                        }
                        ui.vertical(|ui| {
                            ui.strong(&item.name)
                                .on_hover_text(item.path.display().to_string());
                            ui.small(&item.modified);
                            if ui.button("Recover copy").clicked() {
                                selected = Some(item.path.clone());
                            }
                        });
                    });
                }
            });
        if let Some(path) = selected {
            self.recovery_browser = None;
            self.open_project(path, true);
        } else if !open {
            self.recovery_browser = None;
        } else if let Some(page) = page {
            self.recovery_browser = Some(Browser::new(browser.folder.clone(), page, ctx));
        }
    }
}

#[test]
fn recovery_dates_include_leap_days() {
    assert_eq!(
        timestamp(UNIX_EPOCH + Duration::from_secs(1709164800)),
        "2024-02-29  00:00:00 UTC"
    );
}

#[test]
fn autosave_browser_lists_newest_thumbnails_and_opens_a_copy() {
    let ctx = egui::Context::default();
    let mut app = Studio::with_context(&ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Julia-test-1234-56.mandelbrot");
    let mut project = app.project_snapshot();
    project.scene.iterations = 98;
    project.write(&path).unwrap();
    let original = std::fs::read(&path).unwrap();
    app.recovery_browser = Some(Browser::new(dir.path().to_owned(), 0, &ctx));
    let end = Instant::now() + Duration::from_secs(10);
    while !app.recovery_browser.as_ref().unwrap().done {
        let _ = headless(&ctx, egui::RawInput::default(), |_| app.show_recovery(&ctx));
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
    }
    let browser = app.recovery_browser.take().unwrap();
    assert_eq!(browser.items[0].name, "Julia-test");
    assert_eq!(
        browser.items[0].thumbnail.as_ref().unwrap().resolution(),
        [128, 72]
    );
    app.open_project(path.clone(), true);
    assert_eq!(app.iterations, 98);
    assert!(app.project_files.path.is_none());
    assert!(app.project_files.is_dirty(&app.project_snapshot()));
    assert_eq!(std::fs::read(path).unwrap(), original);
}

#[test]
fn timeline_thumbnail_uses_playhead_camera_and_loop_blend() {
    let mut studio = Studio::with_context(&egui::Context::default());
    studio.timeline.preview = true;
    studio.video_options.zoom_change = 3.;
    studio.video_options.colour_speed = 0.;
    let mut p = studio.project_snapshot();
    let render = |project: Project| thumbnail(project, &AtomicU64::new(1)).unwrap();
    let first = render(p.clone());
    p.playhead = crate::timeline::Position::END;
    assert!(first != render(p.clone()));
    p.video.blend_frames = 2;
    assert!(first == render(p));
}
