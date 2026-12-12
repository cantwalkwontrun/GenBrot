use super::*;
use std::path::Path;

pub(super) struct CheckedJob {
    pub job: VideoJob,
    pub request: VideoRequest,
    pub snapshot: Option<Project>,
    pub report: video::Preflight,
    pub accept_size: bool,
}

fn space(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.2} GiB", bytes as f64 / 1073741824.)
    } else {
        format!("{:.1} MiB", bytes as f64 / 1048576.)
    }
}

impl CheckedJob {
    pub(super) fn storage_warning(&self) -> bool {
        self.report
            .available
            .is_none_or(|free| free < self.report.checkpoint_bytes.saturating_add(64 << 20))
    }
    fn show_report(&mut self, ui: &mut egui::Ui, warn: bool) {
        let check = &self.report;
        let options = &self.request.options;
        ui.label(check.destination.display().to_string());
        ui.separator();
        ui.label(format!(
            "{} × {}  ·  {} fps  ·  {} frames  ·  {:.2} s",
            options.width,
            options.height,
            options.fps,
            check.frames,
            options.output_seconds()
        ));
        if options.active_blend() > 0 {
            ui.label(format!("Loop blend · {} frames", options.active_blend()));
        }
        if options.repeat_count > 1 || options.ping_pong {
            ui.label(format!(
                "{} source frames  ·  {} × {}",
                options.timing().frames(),
                options.repeat_count,
                if options.ping_pong {
                    "ping-pong"
                } else {
                    "forward"
                }
            ));
        }
        ui.label(format!("{} encoder test passed", check.encoder));
        for processor in &check.processors {
            ui.small(processor);
        }
        ui.label(format!("Checkpoints   {}", check.cache));
        if options.checkpoints {
            ui.label(format!(
                "{} of raw frame data before PNG compression",
                space(check.checkpoint_bytes)
            ));
        }
        let free = check
            .available
            .map(space)
            .unwrap_or_else(|| "Unknown".into());
        ui.label(format!("Free space   {free}"));
        ui.small(
            "Allow extra space for the MP4. The frame estimate includes previously saved frames.",
        );
        if warn {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Available space may be insufficient.",
            );
            ui.checkbox(&mut self.accept_size, "Continue with this storage estimate");
        }
        if let Some(message) = &check.problem {
            ui.colored_label(ui.visuals().error_fg_color, message);
        }
    }
}

impl Studio {
    pub(super) fn repeat_controls(&mut self, ui: &mut egui::Ui) {
        let options = &mut self.video_options;
        ui.label("Repeat count (total plays)");
        ui.add(egui::Slider::new(
            &mut options.repeat_count,
            1..=crate::timeline::MAX_REPEATS,
        ))
        .on_hover_text("One plays the animation once. The timeline and MP4 use the same count.");
        ui.checkbox(&mut options.ping_pong, "Ping-pong")
            .on_hover_text("Reverse the camera, colour motion and formula keys on the return trip. Turning points play once per cycle.");
        ui.horizontal_wrapped(|ui| {
            ui.label("Target length");
            ui.add(
                egui::DragValue::new(&mut self.fit_target)
                    .range(0.001..=12000.)
                    .speed(0.1)
                    .suffix(" s"),
            );
            if ui
                .button("Fit to duration")
                .on_hover_text(
                    "Set the closest whole-frame duration using this frame rate and repeat count.",
                )
                .clicked()
            {
                options.fit_duration(self.fit_target);
            }
        });
        if !options.ping_pong && options.timing().frames() > 1 {
            ui.label("Loop blend (frames)");
            let last = options.timing().last_frame();
            ui.add(egui::Slider::new(&mut options.blend_frames, 0..=last).logarithmic(true))
                .on_hover_text("Fade the final frames towards the first image. Zero keeps the original ending.");
        }
        ui.small(format!(
            "Complete video  ·  {:.2} s  ·  {} frames",
            options.output_seconds(),
            options.output_frames()
        ));
        if options.ping_pong && options.timing().frames() < 3 {
            ui.small("Use at least three forward frames for a visible return trip.");
        }
        if options.output_frames() > options.timing().frames() && !options.checkpoints {
            ui.small("Enable checkpoints to reuse frames on repeat plays.");
        }
        if ui
            .add_enabled(
                self.formula.can_render()
                    && self.inspect.pending.is_none()
                    && self.active_video.is_none(),
                egui::Button::new("Compare first and last frames"),
            )
            .clicked()
        {
            self.inspect_frames(ui.ctx(), false, true);
        }
    }

    pub(super) fn confirm_export(&mut self, ctx: &egui::Context, job: CheckedJob) {
        self.run_video(ctx, job.job, job.request, job.snapshot, false);
    }

    pub(super) fn show_check(&mut self, ctx: &egui::Context) {
        let Some(mut ready) = self.checked.take() else {
            return;
        };
        let mut start = false;
        let mut fresh = false;
        let mut cancel = false;
        let accent = self.appearance.theme.accent();
        let surface = ctx.global_style().visuals.window_fill;
        let response = self.themed_modal(ctx, "preflight").show(ctx, |ui| {
            ui.set_width(470.);
            ui.horizontal(|ui| {
                brand_icon(ui, 30.);
                ui.label(
                    RichText::new("Review video export")
                        .heading()
                        .size(19.)
                        .color(accent),
                );
            });
            ui.add_space(7.);
            let warn = ready.storage_warning();
            egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 190.).max(80.))
                .show(ui, |ui| ready.show_report(ui, warn));
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let allowed = ready.report.problem.is_none() && (!warn || ready.accept_size);
                let label = RichText::new("Start export").strong().color(surface);
                start = ui
                    .add_enabled(allowed, egui::Button::new(label).fill(accent))
                    .clicked();
                fresh = ui.button("Fresh render under new name").clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        if start {
            self.confirm_export(ctx, *ready);
        } else if fresh {
            let path = Path::new(&ready.report.destination);
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            let output = path
                .with_file_name(format!("{stem}-{stamp}.mp4"))
                .to_string_lossy()
                .into_owned();
            ready.request.options.output.clone_from(&output);
            if let Some(project) = &mut ready.snapshot {
                project.video.output = output;
            }
            self.run_video(ctx, ready.job, ready.request, ready.snapshot, true);
        } else if !cancel && !response.should_close() {
            self.checked = Some(ready);
        } else if self.queue.checked() {
            self.queue.finish("Skipped at export review");
            ctx.request_repaint();
        }
    }
}

struct Image {
    renderer: String,
    frame: Arc<colour_worker::Frame>,
}

struct Study {
    info: String,
    images: Vec<Image>,
    difference: Option<f64>,
    compare_processors: bool,
}

impl Study {
    fn endpoints(request: VideoRequest, control: &VideoControl) -> Result<Self, String> {
        let last = request.options.output_frames() - 1;
        let mut start = Self::render(request.clone(), 0, false, control)?;
        let mut end = Self::render(request, last, false, control)?;
        start.info = "Loop boundary · final output colours, including any blend".into();
        start.images[0].renderer.insert_str(0, "First · ");
        end.images[0].renderer.insert_str(0, "Last · ");
        start.images.append(&mut end.images);
        Ok(start)
    }

    fn render(
        mut request: VideoRequest,
        frame: u32,
        compare: bool,
        control: &VideoControl,
    ) -> Result<Self, String> {
        video::validate_render(&request)?;
        let timing = request.timing();
        let source = request.options.repeats().source(timing, frame);
        let pos = timing.position(source);
        let colours = request.frame_colours(pos);
        let (_, formula) = request.geometry_at(pos);
        let mut info = format!(
            "Frame {} / {}  ·  {:.4} s  ·  {} × {}  ·  {} iterations  ·  {}×{} samples  ·  phase {:.6}",
            frame + 1,
            request.options.output_frames(),
            f64::from(frame) / f64::from(timing.fps),
            request.options.width,
            request.options.height,
            request.options.iterations,
            request.options.samples,
            request.options.samples,
            colours.phase
        );
        if let Some(formula) = formula {
            for (name, value) in formula.evaluated_parameters() {
                info.push_str(&format!("  ·  {name} = {value}"));
            }
        }
        let weight = request.options.blend_weight(source);
        if weight > 0.0 {
            info.push_str(&format!("  ·  {:.1}% first frame", weight * 100.));
        }
        let mut images = Vec::new();
        let mut difference = None;
        let processors = if compare {
            vec![Backend::Cpu, Backend::Gpu]
        } else {
            vec![request.backend]
        };
        // Drop each sample buffer before starting the next processor.
        for backend in processors {
            if control.is_cancelled() {
                return Err("Cancelled".into());
            }
            request.backend = backend;
            let mut rendered = request.render_frame(pos, control)?;
            let mut rgba = fractal::colourise(&rendered, &colours);
            drop(std::mem::take(&mut rendered.values));
            if weight > 0. {
                let start = crate::timeline::Position::START;
                let first = request.render_frame(start, control)?;
                video::blend(
                    &mut rgba,
                    &fractal::colourise(&first, &request.frame_colours(start)),
                    weight,
                );
                if !first.renderer.starts_with("GPU") && rendered.renderer.starts_with("GPU") {
                    rendered.renderer = format!("Mixed · first frame {}", first.renderer);
                }
            }
            if let Some(cpu) = images.first() {
                let cpu: &Image = cpu;
                if rendered.renderer.starts_with("GPU") {
                    let count = cpu
                        .frame
                        .rgba
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(rgba.as_chunks::<4>().0.iter())
                        .filter(|(a, b)| a != b)
                        .count();
                    difference =
                        Some(count as f64 * 100. / (rendered.width * rendered.height) as f64);
                }
            }
            images.push(Image {
                renderer: format!(
                    "{} requested  ·  {}  ·  {:.2} s",
                    backend.label(),
                    rendered.renderer,
                    rendered.elapsed.as_secs_f64()
                ),
                frame: Arc::new(colour_worker::Frame {
                    generation: rendered.generation,
                    time: Some(timing.seconds_at(pos)),
                    preview: false,
                    size: [rendered.width, rendered.height],
                    rgba,
                }),
            });
        }
        Ok(Self {
            info,
            images,
            difference,
            compare_processors: compare,
        })
    }
}

type Pending = (Arc<VideoControl>, mpsc::Receiver<Result<Study, String>>);
#[derive(Default)]
pub(super) struct Inspector {
    open: bool,
    pending: Option<Pending>,
    study: Option<Study>,
    textures: Vec<TextureHandle>,
    error: String,
    centre: egui::Pos2,
    zoom: f32,
}

impl Inspector {
    fn stop(&mut self) {
        if let Some((control, _)) = self.pending.take() {
            control.cancel();
        }
    }
}

impl Drop for Inspector {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Studio {
    pub(super) fn inspection_buttons(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let enabled=self.formula.can_render() && self.inspect.pending.is_none() && self.active_video.is_none();
            for (label,compare) in [("Full-resolution frame",false), ("Compare CPU / GPU",true)] {
                if ui.add_enabled(enabled, egui::Button::new(label))
                    .on_hover_text("Render the playhead at export quality. Click an image to centre both views.")
                    .clicked() {
                    self.start_inspection(ui.ctx(),compare);
                }
            }
        });
    }

    fn start_inspection(&mut self, ctx: &egui::Context, compare: bool) {
        self.inspect_frames(ctx, compare, false);
    }

    fn inspect_frames(&mut self, ctx: &egui::Context, compare: bool, endpoints: bool) {
        if self.coordinate_dirty && !self.apply_coordinate_inputs() {
            self.video_status = "Apply valid coordinates before inspecting a frame.".into();
            return;
        }
        let Ok(formula) = self.formula.active() else {
            return;
        };
        self.timeline.pause();
        let request = self.video_request(formula);
        let frame = self.timeline.output_frame(request.timing());
        let control = Arc::new(VideoControl::new());
        let worker = control.clone();
        let context = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.inspect = Inspector::default();
        self.inspect.open = true;
        self.inspect.centre = egui::pos2(0.5, 0.5);
        self.inspect.zoom = 1.;
        match std::thread::Builder::new()
            .name("frame-inspector".into())
            .spawn(move || {
                let _ = tx.send(if endpoints {
                    Study::endpoints(request, &worker)
                } else {
                    Study::render(request, frame, compare, &worker)
                });
                context.request_repaint();
            }) {
            Ok(_) => self.inspect.pending = Some((control, rx)),
            Err(error) => self.inspect.error = error.to_string(),
        }
    }
    pub(super) fn show_inspector(&mut self, ctx: &egui::Context) {
        let inspect = &mut self.inspect;
        if !inspect.open {
            return;
        }
        if let Some((_, rx)) = &inspect.pending {
            match rx.try_recv() {
                Ok(result) => {
                    inspect.pending = None;
                    match result {
                        Ok(study) => {
                            for item in &study.images {
                                let pixels = egui::ColorImage::from_rgba_unmultiplied(
                                    item.frame.size,
                                    &item.frame.rgba,
                                );
                                inspect.textures.push(ctx.load_texture(
                                    "inspected",
                                    pixels,
                                    TextureOptions::NEAREST,
                                ));
                            }
                            inspect.study = Some(study);
                        }
                        Err(error) => inspect.error = error,
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(120))
                }
                Err(_) => {
                    inspect.pending = None;
                    inspect.error = "Frame worker stopped.".into();
                }
            }
        }
        let mut open = true;
        let mut save = None;
        let mut cancel = false;
        egui::Window::new("Frame inspector")
            .open(&mut open)
            .default_size(egui::vec2(820., 520.))
            .vscroll(true)
            .show(ctx, |ui| {
                if inspect.pending.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Rendering at export resolution…");
                        cancel = ui.button("Cancel").clicked();
                    });
                }
                if !inspect.error.is_empty() {
                    ui.colored_label(Color32::LIGHT_RED, &inspect.error);
                }
                let Some(study) = &inspect.study else {
                    return;
                };
                ui.label(&study.info);
                if let Some(delta) = study.difference {
                    ui.label(format!("{delta:.3}% of output pixels differ in colour"));
                } else if study.compare_processors {
                    ui.colored_label(
                        Color32::YELLOW,
                        "GPU fell back to CPU. See the reason below.",
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::Slider::new(&mut inspect.zoom, 1.0..=64.)
                            .logarithmic(true)
                            .suffix("×")
                            .text("Detail"),
                    );
                    if ui.button("Fit").clicked() {
                        inspect.zoom = 1.;
                        inspect.centre = egui::pos2(0.5, 0.5);
                    }
                    ui.small("Click either image to centre both views.");
                });
                let half = 0.5 / inspect.zoom;
                let c = inspect
                    .centre
                    .clamp(egui::pos2(half, half), egui::pos2(1. - half, 1. - half));
                let uv = egui::Rect::from_center_size(c, Vec2::splat(2. * half));
                ui.columns(study.images.len(), |cols| {
                    for ((ui, item), texture) in
                        cols.iter_mut().zip(&study.images).zip(&inspect.textures)
                    {
                        ui.label(&item.renderer);
                        if ui
                            .add_enabled(
                                self.png_worker.is_none(),
                                egui::Button::new("Save full PNG…"),
                            )
                            .clicked()
                        {
                            save = Some(item.frame.clone());
                        }
                        let size = texture.resolution_vec2();
                        let factor = (ui.available_width() / size.x).min(
                            (ui.clip_rect().bottom() - ui.cursor().top() - 8.).clamp(128., 820.)
                                / size.y,
                        );
                        let response = ui.add(
                            egui::Image::new((texture.id(), size * factor))
                                .uv(uv)
                                .sense(egui::Sense::click()),
                        );
                        if response.clicked()
                            && let Some(point) = response.interact_pointer_pos()
                        {
                            inspect.centre =
                                egui::emath::RectTransform::from_to(response.rect, uv) * point;
                            if inspect.zoom == 1. {
                                inspect.zoom = 2.;
                            }
                            ctx.request_repaint();
                        }
                    }
                });
            });
        if cancel || !open {
            inspect.stop();
            self.inspect = Inspector::default();
        }
        if let Some(frame) = save
            && let Some(mut path) = rfd::FileDialog::new()
                .add_filter("PNG", &["png"])
                .set_file_name("frame.png")
                .save_file()
        {
            if path.extension().is_none() {
                path.set_extension("png");
            }
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
            {
                self.png_status = "Choose a PNG filename.".into();
            } else {
                self.start_png(frame, path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> VideoRequest {
        let mut studio = Studio::with_context(&egui::Context::default());
        studio.formula.load(Some(JULIA.settings()));
        studio.video_options.width = 128;
        studio.video_options.height = 96;
        studio.video_options.seconds = 1.0;
        studio.video_options.fps = 5;
        studio.iterations = 64;
        studio
            .timeline
            .tracks
            .set_key("a", crate::timeline::Position::END, 0.3)
            .unwrap();
        studio.video_request(studio.formula.active().unwrap())
    }
    #[test]
    fn loop_boundary_inspector_compares_final_pixels() {
        let mut request = sample();
        let control = VideoControl::new();
        let raw = Study::endpoints(request.clone(), &control).unwrap();
        assert!(raw.images[0].frame.rgba != raw.images[1].frame.rgba);
        request.options.blend_frames = 3;
        request.options.repeat_count = 3;
        let closed = Study::endpoints(request, &control).unwrap();
        assert!(closed.images[0].frame.rgba == closed.images[1].frame.rgba);
    }
    #[test]
    fn inspector_maps_reverse_frames_to_the_export_palette_and_keys() {
        let mut request = sample();
        request.options.repeat_count = 2;
        request.options.ping_pong = true;
        let control = VideoControl::new();
        let forward = Study::render(request.clone(), 2, false, &control).unwrap();
        let reverse = Study::render(request, 14, false, &control).unwrap();
        assert!(reverse.info.contains("Frame 15 / 16"));
        assert!(reverse.info.contains("2.8000 s"));
        assert!(forward.images[0].frame.rgba == reverse.images[0].frame.rgba);
    }

    #[test]
    fn compatible_checkpoints_resume_with_the_latest_repeat_and_encoder_settings() {
        let dir = tempfile::tempdir().unwrap();
        let studio = Studio::with_context(&egui::Context::default());
        let mut snapshot = studio.project_snapshot();
        snapshot.video.checkpoints = true;
        snapshot.video.output = dir.path().join("clip.mp4").to_string_lossy().into_owned();
        snapshot.video.ffmpeg = dir
            .path()
            .join("unavailable-ffmpeg")
            .to_string_lossy()
            .into_owned();
        let view = SavedView::from(&studio.view);
        snapshot.camera_start = Some(view.clone());
        snapshot.camera_end = Some(view);
        let path = dir.path().join("clip.mp4.frames/resume.mandelbrot");
        for count in [1, 3] {
            snapshot.video.repeat_count = count;
            snapshot.video.ping_pong = count > 1;
            snapshot.video.quality = count * 5;
            let request = snapshot.checkpoint_request().unwrap();
            let result = video::export(
                &request,
                Some(&snapshot),
                Arc::new(VideoControl::new()),
                |_| {},
            );
            assert!(result.unwrap_err().contains("Could not start FFmpeg"));
            let loaded = Project::read(&path).unwrap();
            assert_eq!(loaded.video.repeat_count, count);
            assert_eq!(loaded.video.ping_pong, count > 1);
            assert_eq!(loaded.video.quality, count * 5);
        }
    }

    #[test]
    fn inspector_matches_export_at_the_chosen_frame() {
        let request = sample();
        let control = VideoControl::new();
        let study = Study::render(request.clone(), 2, false, &control).unwrap();
        let p = request.timing().position(2);
        assert!(study.info.contains("a = 0.3"));
        let rendered = request.render_frame(p, &control).unwrap();
        assert_eq!(
            study.images[0].frame.rgba,
            fractal::colourise(&rendered, &request.frame_colours(p))
        );
    }

    #[test]
    #[ignore = "requires a hardware GPU"]
    fn comparison_and_escape_thresholds() {
        let mut request = sample();
        let control = VideoControl::new();
        for seed in ["0.39999", "0.4", "0.40001"] {
            let mut f = JULIA.settings();
            f.seed = seed.into();
            f.recurrence = "z^2+c".into();
            f.escape_radius = 0.4;
            let program = f.compile().unwrap();
            request.formula = Some(f.snapshot(&program));
            let study = Study::render(request.clone(), 0, true, &control).unwrap();
            assert!(study.difference.is_some(), "{}", study.images[1].renderer);
            let mut counts = Vec::new();
            for backend in [Backend::Cpu, Backend::Gpu] {
                request.backend = backend;
                let result = request
                    .render_frame(crate::timeline::Position::START, &control)
                    .unwrap();
                counts.push(result.values.iter().filter(|v| **v < 0.).count());
            }
            eprintln!("seed {seed}, interior samples CPU/GPU {counts:?}");
            assert!(counts[0].abs_diff(counts[1]) < 20);
            assert_eq!(counts[1] == 0, seed == "0.40001");
        }
    }

    #[test]
    fn precision_limited_coordinates_use_the_relative_path_or_fail_clearly() {
        let mut request = sample();
        request.start.re = Fixed::parse("999999").unwrap();
        request.start.zoom = 10.;
        request.end = request.start.clone();
        let pos = crate::timeline::Position::START;
        assert!(request.frame_request(pos).check_precision().is_err());
        let mut f = JULIA.settings();
        f.seed = "0".into();
        f.recurrence = "z^2+(c-999999)*1e10".into();
        let program = f.compile().unwrap();
        request.formula = Some(f.snapshot(&program));
        let rendered = request.render_frame(pos, &VideoControl::new()).unwrap();
        assert!(rendered.renderer.contains("camera-relative"));
        let distinct: std::collections::HashSet<_> =
            rendered.values[..128].iter().map(|v| v.to_bits()).collect();
        assert!(distinct.len() > 80);
    }

    #[test]
    fn long_paths_keep_preflight_actions_visible_at_minimum_window_size() {
        let ctx = egui::Context::default();
        let mut studio = Studio::with_context(&ctx);
        let mut request = sample();
        request.options.repeat_count = 2;
        request.options.ping_pong = true;
        studio.checked = Some(Box::new(CheckedJob {
            job: VideoJob::Export,
            request,
            snapshot: None,
            report: video::Preflight {
                destination: std::path::PathBuf::from(format!(
                    "{}clip.mp4",
                    "nested folder/".repeat(150)
                )),
                frames: 16,
                available: Some(1 << 30),
                checkpoint_bytes: 0,
                cache: "Off".into(),
                encoder: "H.264".into(),
                problem: None,
                processors: vec!["CPU".into()],
            },
            accept_size: false,
        }));
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(850., 600.));
        let mut draw = || {
            crate::app::headless(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |_| studio.show_check(&ctx),
            )
        };
        let _ = draw();
        let _ = draw();
        let frame = draw();
        for label in ["Start export", "Fresh render under new name", "Cancel"] {
            assert!(frame.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(t) if t.galley.job.text == label &&
                    rect.contains_rect(t.visual_bounding_rect()) && shape.clip_rect.contains_rect(t.visual_bounding_rect()))
            }), "Missing or clipped {label}");
        }
    }

    #[test]
    fn failed_encoder_probe_cleans_up_its_temporary_mp4() {
        let dir = tempfile::tempdir().unwrap();
        let mut request = sample();
        request.options.output = dir.path().join("probe.mp4").to_string_lossy().into_owned();
        request.options.ffmpeg = dir
            .path()
            .join("missing-ffmpeg")
            .to_string_lossy()
            .into_owned();
        let result = video::Preflight::check(&request, &VideoControl::new());
        assert!(matches!(result, Err(ref error) if error.contains("Could not start FFmpeg")));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    #[ignore = "requires FFmpeg with libx264"]
    fn preflight_reports_space_and_checks_real_encoder_without_output() {
        let dir = tempfile::tempdir().unwrap();
        let mut request = sample();
        let file = dir.path().join("probe.mp4");
        request.options.output = file.to_string_lossy().into_owned();
        request.options.checkpoints = true;
        request.options.repeat_count = 2;
        request.options.ping_pong = true;
        let checked = video::Preflight::check(&request, &VideoControl::new()).unwrap();
        assert!(checked.available.unwrap() > 0);
        assert_eq!(checked.frames, 16);
        assert_eq!(checked.processors.len(), 3);
        assert_eq!(checked.checkpoint_bytes, 128 * 96 * 4 * 5);
        assert!(!file.exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        assert!(checked.problem.is_none());
    }
}

#[test]
fn headless_inspector_uploads_the_finished_image_and_exposes_its_controls() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.video_options.width = 80;
    s.video_options.height = 64;
    s.start_inspection(&ctx, false);
    let deadline = Instant::now() + Duration::from_secs(5);
    let draw = |s: &mut Studio| {
        crate::app::headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(850., 600.),
                )),
                ..Default::default()
            },
            |_| s.show_inspector(&ctx),
        )
    };
    while s.inspect.pending.is_some() {
        let _ = draw(&mut s);
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(s.inspect.textures.len(), 1, "{}", s.inspect.error);
    assert_eq!(
        s.inspect.study.as_ref().unwrap().images[0].frame.size,
        [80, 64]
    );
    let _ = draw(&mut s);
    let output = draw(&mut s);
    let labels: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|item| match &item.shape {
            egui::Shape::Text(t) => Some(t.galley.job.text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        labels.iter().any(|text| text.contains("Save full PNG")),
        "{labels:?}"
    );
}
