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
    pub(super) fn approved(mut self) -> Self {
        if self.report.fallback.is_some() {
            self.request.options.use_software_fallback();
            if let Some(s) = &mut self.snapshot {
                s.video.encoder = Encoder::Software;
                s.video.quality = self.request.options.quality;
            }
        }
        self
    }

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
        if let Some([w, h]) = options.draft_content {
            ui.small(format!(
                "Draft image {w} × {h} centred with black bars. Full export is unchanged."
            ));
        }
        ui.small(format!("{} distinct camera poses", check.poses));
        if let Some(summary) = options.blend_summary() {
            ui.colored_label(ui.visuals().warn_fg_color, summary);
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
        let (jump, index) = check.peak;
        if jump > options.height as f64 * 0.25 {
            ui.colored_label(ui.visuals().warn_fg_color,format!("Large camera jump near frame {} · {:.2e} px. Check captures, duration and focal path.",index+2,jump));
        }
        if let Some(reason) = &check.fallback {
            let mut software = options.clone();
            software.use_software_fallback();
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("Hardware encoder unavailable. Review software H.264 at CRF {} before starting.",software.quality),
            )
            .on_hover_text(reason);
        }
        ui.label(format!("{} encoder test passed", check.encoder));
        let mut effective = options.clone();
        if check.fallback.is_some() {
            effective.use_software_fallback();
        }
        ui.small(video::memory_estimate(&effective));
        if let Some(source) = options.source_timing {
            let duration = f64::from(options.repeats().frames(source)) / f64::from(source.fps);
            ui.small(format!(
                "Source {duration:.3} s · draft {:.3} s",
                options.output_seconds()
            ));
            if self.request.draft_stretched() {
                ui.small("Camera, palette and effects are stretched together to fit this draft.");
            }
        }
        for processor in &check.processors {
            if processor.contains("fallback") || processor.contains("uniform formula") {
                ui.colored_label(ui.visuals().warn_fg_color, processor);
            } else {
                ui.small(processor);
            }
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

#[derive(Clone, PartialEq)]
struct PoseGrid {
    start: View,
    end: View,
    camera: crate::cinema::Camera,
    timing: Timing,
    ping: bool,
    focal: bool,
    smooth: bool,
    blend: bool,
}

// Each spoke shows the sampled camera orientation. Bound drawing cost
// independently of clip duration, but inspect every active key.
fn pose_strip(ui: &mut egui::Ui, request: &VideoRequest, label: &str) {
    let o = &request.options;
    let timing = o.timing();
    let cam = &request.colours.camera;
    let effects = &request.colours.effects;
    let mut keys = Vec::new();
    if cam.recorded {
        keys.extend(cam.keys.iter().map(|k| k.0));
    }
    if effects.enabled && effects.recorded {
        keys.extend(effects.keys.iter().map(|k| k.0));
    }
    for name in request.tracks.names() {
        if let Some(track) = request.tracks.track(name) {
            keys.extend(track.keys().iter().map(|k| k.position));
        }
    }
    keys.sort_unstable();
    keys.dedup();
    let missed = |p| o.sample(timing.frame(p)).position != p;
    let count = keys.iter().filter(|p| missed(**p)).count();
    ui.small(format!(
        "{label} · {} frames · {} fps",
        timing.frames(),
        timing.fps
    ));
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.), egui::Sense::hover());
    let paint = ui.painter_at(rect);
    paint.rect_filled(rect, 4., ui.visuals().extreme_bg_color);
    let rail = rect.shrink(8.);
    let x = |f: f64| rail.left() + rail.width() * f as f32;
    let steps = timing.last_frame().min((rail.width() / 13.).max(1.) as u32);
    for j in 0..=steps {
        let i = (j as f64 * timing.last_frame() as f64 / steps.max(1) as f64).round() as u32;
        let sample = o.sample(i);
        let [angle, _, zoom] = cam.timed_pose(sample.position, timing, o.ping_pong);
        let centre = egui::pos2(x(timing.position(i).fraction()), rect.center().y + 3.);
        let tint = if sample.blend == 1. {
            Color32::LIGHT_RED
        } else if sample.transition() {
            Color32::GOLD
        } else {
            ui.visuals().hyperlink_color
        };
        paint.circle_stroke(centre, 5., (1., tint));
        paint.line_segment(
            [
                centre,
                centre + egui::Vec2::angled(angle.to_radians()) * (4. + zoom).min(6.),
            ],
            (1.5, tint),
        );
    }
    for p in keys {
        let colour = if missed(p) {
            Color32::GOLD
        } else {
            Color32::LIGHT_GREEN
        };
        paint.vline(
            x(p.fraction()),
            rect.top() + 2. ..=rect.top() + 10.,
            (2., colour),
        );
    }
    if let Some(pos) = response.hover_pos() {
        let i = timing.frame(crate::timeline::Position::from_fraction(
            ((pos.x - rail.left()) / rail.width().max(1.)).clamp(0., 1.) as f64,
        ));
        let sample = o.sample(i);
        let view = request.geometry_at(sample.position).0;
        let [angle, tilt, lens] = cam.timed_pose(sample.position, timing, o.ping_pong);
        response.on_hover_text(format!("Frame {} · {angle:.1}° · tilt {tilt:.1}° · lens {lens:.2}×\nZoom 10^{:.3} · {:.1}% frame 1",i+1,view.zoom,sample.blend*100.));
    }
    if count > 0 {
        ui.colored_label(ui.visuals().warn_fg_color,format!("{count} key times between samples or replaced. Increase FPS or move keys onto frames."));
    }
}
impl Studio {
    pub(super) fn camera_summary(&self, ui: &mut egui::Ui) {
        if let Some(text) = self.video_options.blend_summary() {
            ui.small(text);
        }
        let request = self.video_request(None);
        ui.collapsing("Compare source and draft poses",|ui|{
            pose_strip(ui,&request,"Source");
            let mut draft=request.clone();draft.plan_draft(self.pad_drafts);
            pose_strip(ui,&draft,"Draft");
            ui.small("Spokes show rotation. Green ticks mark sampled keys, gold ticks mark missed keys. Gold poses blend and red poses repeat frame 1. Long clips show selected poses.");
            let min=self.active_minimum();
            ui.small(format!("Minimum forward duration · {min} frames · {:.3} s",min as f64/request.options.fps as f64));
        });
        let grid = PoseGrid {
            start: request.start.clone(),
            end: request.end.clone(),
            camera: self.colours.camera.clone(),
            timing: request.timing(),
            ping: request.options.ping_pong,
            focal: request.options.focal_path,
            smooth: request.options.smooth_camera,
            blend: request.options.active_blend() > 0,
        };
        let id = ui.make_persistent_id("sampled_camera_poses");
        let cached = ui.data(|d| d.get_temp::<(PoseGrid, usize)>(id));
        if let Some((old, n)) = cached
            && old == grid
        {
            ui.small(format!("{n} distinct camera poses · {} source frames",request.timing().frames()))
                .on_hover_text("Exact camera transforms used by the clip. A fully replaced final frame is excluded. Repeats reuse source frames.");
        } else if ui.small_button("Count camera poses").clicked() {
            let count = request.distinct_poses();
            ui.data_mut(|d| d.insert_temp(id, (grid, count)));
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn export_summary(&mut self, ui: &mut egui::Ui, draft: bool) {
        let mut req = self.video_request(None);
        if draft {
            req.plan_draft(self.pad_drafts);
        }
        let o = &req.options;
        let label = if draft { "Draft" } else { "Full export" };
        ui.small(format!(
            "{label} · {} × {} · {} fps · {} · {:.3} s",
            o.width,
            o.height,
            o.fps,
            o.encoder.name(),
            o.output_seconds()
        ));
        if draft && req.draft_stretched() {
            ui.small(format!(
                "Source {:.3} s · draft stretches the motion and effects together.",
                self.video_options.output_seconds()
            ));
            let target = self.video_options.stretch_target(o.output_seconds());
            if target.output_seconds() <= self.video_options.output_seconds() {
                return;
            }
            ui.small(format!(
                "Achievable duration · {:.3} s",
                target.output_seconds()
            ));
            if ui.small_button("Stretch timeline to fit draft")
                .on_hover_text("Lengthen the project to match the draft duration at full frame rate. Undo restores your original timing.")
                .clicked() {
                self.stretch_to_draft(o.output_seconds());
            }
        }
    }

    fn stretch_to_draft(&mut self, seconds: f64) {
        self.video_options = self.video_options.stretch_target(seconds);
        self.fit_automation();
        self.timeline.retime(self.video_timing());
        self.needs_render |= self.timeline.preview;
    }

    pub(super) fn repeat_controls(&mut self, ui: &mut egui::Ui) {
        let minimum = self.active_minimum();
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
                let mut target = options.clone();
                target.fit_duration(self.fit_target);
                options.set_forward_frames(target.timing().frames().max(minimum));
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
                egui::Button::new("Inspect loop and effects"),
            )
            .clicked()
        {
            self.inspect_frames(ui.ctx(), Inspection::Endpoints);
        }
    }

    pub(super) fn confirm_export(&mut self, ctx: &egui::Context, job: CheckedJob) {
        let job = job.approved();
        self.run_video(ctx, job.job, job.request, job.snapshot, false);
    }

    pub(super) fn show_check(&mut self, ctx: &egui::Context) {
        let Some(mut ready) = self.checked.take() else {
            return;
        };
        let mut start = false;
        let mut fresh = false;
        let mut repair = false;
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
            let o=&ready.request.options;
            let name=ready.report.destination.file_name().unwrap_or_default().to_string_lossy();
            ui.add(egui::Label::new(format!("{name} · {} × {} · {}",o.width,o.height,ready.report.encoder)).truncate()).on_hover_text(ready.report.destination.display().to_string());
            let uses=|name:&str|ready.report.processors.iter().any(|p|p.split_once("  ·  ").map_or(p.as_str(),|(_,reason)|reason).starts_with(name));
            let cpu=uses("CPU");
            let gpu=uses("GPU");
            let precision=match (cpu,gpu) {
                (true,true)=>"Mixed precision · GPU and CPU",
                (false,true)=>"GPU · single precision",
                _=>"CPU · double precision or deep zoom"
            };
            ui.small(format!("Sampled frames · {precision}"));
            ui.horizontal_wrapped(|ui| {
                let allowed = ready.report.problem.is_none() && (!warn || ready.accept_size);
                let label = RichText::new("Start export").strong().color(surface);
                start = ui
                    .add_enabled(allowed, egui::Button::new(label).fill(accent))
                    .clicked();
                fresh = ui.button("Fresh render under new name").clicked();
                if ready.report.repairable && ready.snapshot.is_some(){
                    repair=ui.button("Back up and rebuild resume project").on_hover_text("Preserve the damaged file as a .bak and rebuild it from this matching project. The frame files stay intact.").clicked();
                }
                cancel = ui.button("Cancel").clicked();
            });
        });
        if start {
            self.confirm_export(ctx, *ready);
        } else if repair {
            self.spawn_video(ctx, ready.job, ready.request, ready.snapshot, true, true);
        } else if fresh {
            let path = Path::new(&ready.report.destination);

            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            let output = video::sibling_mp4(path, &format!("-{stamp}"))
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

// Keep one reduced, unprocessed frame. Reapply time-dependent effects on
// the export clock without rerendering the fractal or caching a whole movie.
struct EffectPlayback {
    request: VideoRequest,
    base: Vec<u8>,
    size: [usize; 2],
}
impl EffectPlayback {
    fn new(mut request: VideoRequest, control: &VideoControl) -> Result<Self, String> {
        let scale = (512. / request.options.width as f64)
            .min(288. / request.options.height as f64)
            .min(1.);
        request.options.width = ((request.options.width as f64 * scale).round() as u32).max(1);
        request.options.height = ((request.options.height as f64 * scale).round() as u32).max(1);
        request.options.samples = 1;
        let start = crate::timeline::Position::START;
        let field = request.render_frame(start, control)?;
        let mut colours = request.frame_colours(start);
        colours.effects.enabled = false;
        let base = fractal::colourise(&field, &colours);
        Ok(Self {
            request,
            base,
            size: [field.width, field.height],
        })
    }
    fn show(
        &self,
        ui: &mut egui::Ui,
        clock: &mut Option<Instant>,
        texture: &mut Option<(u32, TextureHandle)>,
    ) {
        let opts = &self.request.options;
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if clock.is_some() {
                    "Stop effects preview"
                } else {
                    "Play effects at export speed"
                })
                .clicked()
            {
                *clock = if clock.is_some() {
                    None
                } else {
                    Some(Instant::now())
                };
            }
            ui.small(format!(
                "{} fps · effects only on a fixed, reduced first frame",
                opts.fps
            ));
        });
        let Some(start) = clock else { return };
        let output = ((start.elapsed().as_secs_f64() * opts.fps as f64) as u64
            % opts.output_frames() as u64) as u32;
        let sample = opts.sample(output);
        let frame = sample.source;
        if texture.as_ref().is_none_or(|(prev, _)| *prev != frame) {
            let mut pixels = self.base.clone();
            self.request.frame_colours(sample.position).effects.apply(
                &mut pixels,
                self.size[0],
                self.size[1],
                0,
            );
            if sample.transition() {
                let mut first = self.base.clone();
                self.request
                    .frame_colours(crate::timeline::Position::START)
                    .effects
                    .apply(&mut first, self.size[0], self.size[1], 0);
                video::blend(&mut pixels, &first, sample.blend);
            }
            let image = egui::ColorImage::from_rgba_unmultiplied(self.size, &pixels);
            if let Some((prev, tex)) = texture {
                *prev = frame;
                tex.set(image, TextureOptions::LINEAR);
            } else {
                *texture = Some((
                    frame,
                    ui.ctx()
                        .load_texture("Effect timing", image, TextureOptions::LINEAR),
                ));
            }
        }
        if let Some((_, tex)) = texture {
            ui.image(&*tex);
        }
        ui.ctx().request_repaint();
    }
}

struct Study {
    cropped: bool,
    info: String,
    images: Vec<Image>,
    difference: Option<f64>,
    compare_processors: bool,
    playback: Option<EffectPlayback>,
}

impl Study {
    fn endpoints(request: VideoRequest, control: &VideoControl) -> Result<Self, String> {
        let last = request.options.output_frames() - 1;
        let mut study = Self::render(request.clone(), last.saturating_sub(1), false, control)?;
        for frame in [last, 0, last.min(1)] {
            study
                .images
                .append(&mut Self::render(request.clone(), frame, false, control)?.images);
        }
        let mut duplicates = Vec::new();
        for (i, label) in ["ending", "join", "opening"].into_iter().enumerate() {
            if study.images[i].frame.rgba == study.images[i + 1].frame.rgba {
                duplicates.push(label);
            }
        }
        for (image, label) in
            study
                .images
                .iter_mut()
                .zip(["Before last", "Last", "First", "After first"])
        {
            image.renderer.insert_str(0, &format!("{label} · "));
        }
        let a = &study.images[1].frame.rgba;
        let b = &study.images[2].frame.rgba;
        let changed = a
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0)
            .filter(|(x, y)| x != y)
            .count();
        study.difference = Some(400. * changed as f64 / a.len() as f64);
        study.info = if last == 0 {
            "One-frame clip · every position shows the same frame".into()
        } else if duplicates.is_empty() {
            "Loop boundary · no adjacent duplicates".into()
        } else {
            format!(
                "Loop boundary · identical frames at {}",
                duplicates.join(", ")
            )
        };
        study.playback = Some(EffectPlayback::new(request, control)?);
        Ok(study)
    }

    fn render(
        request: VideoRequest,
        frame: u32,
        compare: bool,
        control: &VideoControl,
    ) -> Result<Self, String> {
        Self::render_region(request, frame, compare, false, control)
    }

    fn render_region(
        mut request: VideoRequest,
        frame: u32,
        compare: bool,
        crop: bool,
        control: &VideoControl,
    ) -> Result<Self, String> {
        video::validate_render(&request)?;
        let (w, h) = (
            request.options.width as usize,
            request.options.height as usize,
        );
        let (width, height) = if crop {
            (w.min(384), h.min(256))
        } else {
            (w, h)
        };
        let timing = request.timing();
        let sample = request.options.sample(frame);
        let pos = sample.position;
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
        info.push_str(&format!(
            " · {} · {}",
            request.options.encoder.name(),
            video::memory_estimate(&request.options)
        ));
        if crop {
            info.push_str(&format!(
                " · Centre crop {width} × {height} at 1:1 sampling"
            ));
        }
        if let Some(formula) = formula {
            for (name, value) in formula.evaluated_parameters() {
                info.push_str(&format!("  ·  {name} = {value}"));
            }
        }
        let weight = sample.blend;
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
            let start_time = Instant::now();
            let pixels = |position| {
                let mut output = Vec::with_capacity(width * height * 4);
                let renderer = request.write_region(
                    position,
                    control,
                    &mut output,
                    crop.then_some([width, height]),
                )?;
                Ok::<_, String>((output, renderer))
            };
            let (mut rgba, mut renderer) = pixels(pos)?;
            if sample.transition() {
                let (first, name) = pixels(crate::timeline::Position::START)?;
                video::blend(&mut rgba, &first, weight);
                if renderer != name {
                    renderer = format!("Mixed · {renderer} + {name}");
                }
            }
            if let Some(cpu) = images.first() {
                let cpu: &Image = cpu;
                if renderer.starts_with("GPU") {
                    let count = cpu
                        .frame
                        .rgba
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(rgba.as_chunks::<4>().0.iter())
                        .filter(|(a, b)| a != b)
                        .count();
                    difference = Some(count as f64 * 100. / (width * height) as f64);
                }
            }
            images.push(Image {
                renderer: format!(
                    "{} requested  ·  {}  ·  {:.2} s",
                    backend.label(),
                    renderer,
                    start_time.elapsed().as_secs_f64()
                ),
                frame: Arc::new(colour_worker::Frame {
                    generation: control.generation.load(Ordering::Relaxed),
                    time: Some(timing.seconds_at(pos)),
                    preview: false,
                    size: [width, height],
                    colours: colours.clone(),
                    first_colours: None,
                    rgba,
                }),
            });
        }
        Ok(Self {
            cropped: (width, height) != (w, h),
            info,
            images,
            difference,
            compare_processors: compare,
            playback: None,
        })
    }
}

#[derive(Default)]
pub(super) struct Loupe {
    texture: Option<TextureHandle>,
    region: [usize; 4],
}

impl Loupe {
    fn region([w, h]: [usize; 2], point: egui::Pos2, side: usize) -> [usize; 4] {
        let (width, height) = (side.min(w), side.min(h));
        let x = (point.x * w as f32) as usize;
        let y = (point.y * h as f32) as usize;
        [
            x.saturating_sub(width / 2).min(w - width),
            y.saturating_sub(height / 2).min(h - height),
            width,
            height,
        ]
    }

    fn crop(
        frame: &colour_worker::Frame,
        [left, top, width, height]: [usize; 4],
    ) -> egui::ColorImage {
        let mut pixels = Vec::with_capacity(width * height);
        for y in top..top + height {
            let start = (y * frame.size[0] + left) * 4;
            pixels.extend(
                frame.rgba[start..start + 4 * width]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| Color32::from_rgb(p[0], p[1], p[2])),
            );
        }
        egui::ColorImage::new([width, height], pixels)
    }

    pub(super) fn show(
        &mut self,
        ui: &egui::Ui,
        frame: &colour_worker::Frame,
        point: egui::Pos2,
        rect: egui::Rect,
        uv: egui::Rect,
    ) {
        let dpi = ui.ctx().pixels_per_point();
        let bounds = ui.clip_rect().intersect(ui.max_rect());
        let side = (((bounds.width().min(bounds.height()) - 12.) * dpi * 0.55) as usize)
            .min(360)
            .min(ui.ctx().input(|i| i.max_texture_side));
        if side == 0 {
            return;
        }
        let region = Self::region(frame.size, point, side);
        if region != self.region {
            let pixels = Self::crop(frame, region);
            if let Some(tex) = &mut self.texture {
                tex.set(pixels, TextureOptions::NEAREST);
            } else {
                self.texture = Some(ui.ctx().load_texture(
                    "1:1 loupe",
                    pixels,
                    TextureOptions::NEAREST,
                ));
            }
            self.region = region;
        }
        let [left, top, w, h] = region;
        let size = egui::vec2(w as f32, h as f32) / dpi;
        let project = egui::emath::RectTransform::from_to(uv, rect);
        let corner = |x: usize, y: usize| {
            project
                * egui::pos2(
                    x as f32 / frame.size[0] as f32,
                    y as f32 / frame.size[1] as f32,
                )
        };
        let sample = egui::Rect::from_min_max(corner(left, top), corner(left + w, top + h));
        ui.painter().with_clip_rect(rect).rect_stroke(
            sample,
            0,
            egui::Stroke::new(1., ui.visuals().hyperlink_color),
            egui::StrokeKind::Outside,
        );
        let x = if sample.center().x > rect.center().x {
            bounds.left() + 5.
        } else {
            bounds.right() - 5. - size.x
        };
        let pos = egui::pos2(
            (x * dpi).round() / dpi,
            ((rect.top() + 5.)
                .min(bounds.bottom() - size.y - 5.)
                .max(bounds.top() + 5.)
                * dpi)
                .round()
                / dpi,
        );
        let target = egui::Rect::from_min_size(pos, size);
        let painter = ui.painter();
        painter.rect_filled(target.expand(2.), 1, ui.visuals().hyperlink_color);
        painter.image(
            self.texture.as_ref().unwrap().id(),
            target,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
            Color32::WHITE,
        );
    }
}

// Reduce with logical OR so isolated differences remain visible even in an 8K frame.
fn difference_mask(
    a: &colour_worker::Frame,
    b: &colour_worker::Frame,
    [w, h]: [usize; 2],
) -> egui::ColorImage {
    let [width, height] = a.size;
    let mut mask = vec![Color32::TRANSPARENT; w * h];
    for (i, (x, y)) in a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .enumerate()
    {
        if x != y {
            mask[(i / width * h / height) * w + (i % width * w / width)] =
                Color32::from_rgb(255, 44, 145);
        }
    }
    egui::ColorImage::new([w, h], mask)
}

type Pending = (Arc<VideoControl>, mpsc::Receiver<Result<Study, String>>);
#[derive(Default)]
pub(super) struct Inspector {
    open: bool,
    pending: Option<Pending>,
    study: Option<Study>,
    textures: Vec<TextureHandle>,
    loupes: Vec<Loupe>,
    show_loupe: bool,
    show_diff: bool,
    clock: Option<Instant>,
    motion: Option<(u32, TextureHandle)>,
    diff: Option<TextureHandle>,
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

#[derive(Clone, Copy)]
enum Inspection {
    Single,
    Compare,
    Centre,
    Endpoints,
}

impl Studio {
    pub(super) fn inspection_buttons(&mut self, ui: &mut egui::Ui) {
        let enabled = self.formula.can_render()
            && self.inspect.pending.is_none()
            && self.active_video.is_none();
        for (label, compare, icon) in [
            ("Full-resolution frame", false, Mark::Image),
            ("Compare CPU / GPU", true, Mark::Compare),
        ] {
            if ui
                .add_enabled(enabled, icon.row(label))
                .on_hover_text(
                    "Render the playhead at export quality. Click an image to centre both views.",
                )
                .clicked()
            {
                if egui::containers::menu::is_in_menu(ui) {
                    ui.close();
                }
                self.start_inspection(ui.ctx(), compare);
            }
        }
        if ui.add_enabled(enabled,Mark::Crop.row("Compare centre crop"))
            .on_hover_text("Compare CPU and GPU at export scale over the central 384 × 256 pixels. Only the intersecting rows are rendered.")
            .clicked(){
                if egui::containers::menu::is_in_menu(ui){ui.close();}
                self.inspect_frames(ui.ctx(),Inspection::Centre);
            }
    }

    fn start_inspection(&mut self, ctx: &egui::Context, compare: bool) {
        self.inspect_frames(
            ctx,
            if compare {
                Inspection::Compare
            } else {
                Inspection::Single
            },
        );
    }

    fn inspect_frames(&mut self, ctx: &egui::Context, mode: Inspection) {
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
                let _ = tx.send(match mode {
                    Inspection::Endpoints => Study::endpoints(request, &worker),
                    Inspection::Centre => Study::render_region(request, frame, true, true, &worker),
                    _ => {
                        Study::render(request, frame, matches!(mode, Inspection::Compare), &worker)
                    }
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
                                let pixels = still::inspector_pixels(
                                    &item.frame,
                                    ctx.input(|i| i.max_texture_side).min(2048),
                                );
                                inspect.loupes.push(Loupe::default());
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
                let pair=usize::from(study.playback.is_some());
                if let Some(playback)=&study.playback{
                    playback.show(ui,&mut inspect.clock,&mut inspect.motion);
                }
                if let Some(delta) = study.difference {
                    ui.label(format!("{delta:.3}% of inspected pixels differ in colour"));
                    ui.checkbox(&mut inspect.show_diff,"Highlight differences in pink").on_hover_text("Marks every differing pixel on both previews. The loupe and saved files keep the original colours.");
                    if inspect.show_diff && inspect.diff.is_none(){
                        let size=inspect.textures[0].resolution();
                        let mask=difference_mask(&study.images[pair].frame,&study.images[pair+1].frame,size);
                        inspect.diff=Some(ctx.load_texture("CPU GPU differences",mask,TextureOptions::NEAREST));
                    }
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
                ui.horizontal_wrapped(|ui|{
                    ui.checkbox(&mut inspect.show_loupe,"1:1 loupe");
                    if inspect.show_loupe {ui.small("Hover to sample original pixels. Click to pin the same centre in both views.");}
                });
                let half = 0.5 / inspect.zoom;
                let c = inspect
                    .centre
                    .clamp(egui::pos2(half, half), egui::pos2(1. - half, 1. - half));
                let uv = egui::Rect::from_center_size(c, Vec2::splat(2. * half));
                ui.columns(study.images.len(), |cols| {
                    let mut areas=Vec::new();
                    let mut hovered=None;
                    for ((ui, item), texture) in
                        cols.iter_mut().zip(&study.images).zip(&inspect.textures)
                    {
                        ui.label(&item.renderer);
                        if ui
                            .add_enabled(
                                self.png_worker.is_none(),
                                egui::Button::new(if study.cropped {format!("Save crop PNG… · {} × {}",item.frame.size[0],item.frame.size[1])} else {"Save full PNG…".into()}),
                            )
                            .clicked()
                        {
                            save = Some(item.frame.clone());
                        }
                        if texture.resolution() != item.frame.size {
                            ui.small("Scaled preview · loupe and PNG use original pixels.");
                        }
                        let size = texture.resolution_vec2();
                        let factor = (ui.available_width() / size.x).min(
                            (ui.clip_rect().bottom() - ui.cursor().top() - 8.).clamp(128., 820.)
                                / size.y,
                        );
                        // Columns justify the widget response to full width. Project
                        // pointer positions using only the actual image rectangle.
                        let (rect,response)=ui.allocate_exact_size(size*factor,egui::Sense::click());
                        ui.painter().image(texture.id(),rect,uv,Color32::WHITE);
                        if inspect.show_diff && (pair..=pair+1).contains(&areas.len()) && let Some(mask)=&inspect.diff {
                            ui.painter().image(mask.id(),rect,uv,Color32::WHITE);
                        }
                        if inspect.show_loupe && rect.height()<90. {
                            ui.allocate_space(egui::vec2(1.,(item.frame.size[1].min(360) as f32/ui.ctx().pixels_per_point()+14.-rect.height()).max(0.)));
                        }
                        areas.push(rect);
                        let project=egui::emath::RectTransform::from_to(rect,uv);
                        if let Some(point)=response.hover_pos().filter(|p|rect.contains(*p)) {
                            hovered=Some(project*point);
                        }
                        if response.clicked()
                            && let Some(point)=response.interact_pointer_pos().filter(|p|rect.contains(*p))
                        {
                            inspect.centre=project*point;
                            if !inspect.show_loupe && inspect.zoom == 1. {
                                inspect.zoom = 2.;
                            }
                            ctx.request_repaint();
                        }
                    }
                    if inspect.show_loupe {
                        let point=hovered.unwrap_or(inspect.centre);
                        for (((ui,item),loupe),rect) in cols.iter().zip(&study.images).zip(&mut inspect.loupes).zip(areas){
                            loupe.show(ui,&item.frame,point,rect,uv);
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
    #[test]
    fn centre_crop_matches_full_export_with_effects_and_blending() {
        let mut s = Studio::with_context(&egui::Context::default());
        s.video_options.width = 512;
        s.video_options.height = 320;
        s.video_options.blend_frames = 3;
        s.colours.effects.enabled = true;
        s.colours.effects.levels[5] = 0.7;
        s.colours.effects.levels[2] = 0.6;
        s.colours.camera.axes[0] = 43.;
        s.backend = Backend::Cpu;
        let q = s.video_request(None);
        let frame = q.timing().last_frame() - 1;
        let c = VideoControl::new();
        let full = Study::render(q.clone(), frame, false, &c).unwrap();
        let crop = Study::render_region(q, frame, true, true, &c).unwrap();
        assert_eq!(crop.images.len(), 2);
        assert_eq!(crop.images[0].frame.size, [384, 256]);
        for (a, b) in full.images[0]
            .frame
            .rgba
            .as_chunks::<{ 512 * 4 }>()
            .0
            .iter()
            .skip(32)
            .zip(
                crop.images[0]
                    .frame
                    .rgba
                    .as_chunks::<{ 384 * 4 }>()
                    .0
                    .iter(),
            )
        {
            assert_eq!(&a[64 * 4..448 * 4], b);
        }
    }

    #[test]
    fn scaled_overlay_keeps_single_pixel_differences() {
        let frame = || colour_worker::Frame {
            generation: 0,
            preview: false,
            time: None,
            size: [8, 8],
            colours: ColourSettings::default(),
            first_colours: None,
            rgba: vec![0; 256],
        };
        let a = frame();
        let mut b = frame();
        b.rgba[252] = 1;
        let mask = difference_mask(&a, &b, [2, 2]);
        assert_eq!(&mask.pixels()[..3], &[Color32::TRANSPARENT; 3]);
        assert_ne!(mask.pixels()[3], Color32::TRANSPARENT);
        assert_eq!(a.rgba[252], 0);
    }
    #[test]
    fn loupe_samples_actual_frame_pixels_at_all_four_edges() {
        let frame = colour_worker::Frame {
            generation: 1,
            preview: false,
            time: None,
            size: [7, 4],
            colours: ColourSettings::default(),
            first_colours: None,
            rgba: (0..28).flat_map(|n| [n, 0, 0, 255]).collect(),
        };
        for (p, expected) in [((0., 0.), 0), ((1., 0.), 4), ((0., 1.), 7), ((1., 1.), 11)] {
            let region = Loupe::region(frame.size, egui::pos2(p.0, p.1), 3);
            let crop = Loupe::crop(&frame, region);
            assert_eq!(crop.resolution(), [3, 3]);
            assert_eq!(crop.pixels()[0].r(), expected);
            assert_eq!(crop.pixels()[8].r(), expected + 16);
        }
        assert_eq!(
            Loupe::region(frame.size, egui::pos2(0.5, 0.5), 256),
            [0, 0, 7, 4]
        );
    }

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
        assert_eq!(raw.images.len(), 4);
        assert!(raw.difference.is_some_and(|p| p > 0.));
        assert!(raw.playback.is_some());
        assert!(raw.images[1].frame.rgba != raw.images[2].frame.rgba);
        request.options.blend_frames = 3;
        request.options.repeat_count = 3;
        let closed = Study::endpoints(request, &control).unwrap();
        assert_eq!(closed.difference, Some(0.));
        assert!(closed.info.contains("join"));
        assert!(closed.images[1].frame.rgba == closed.images[2].frame.rgba);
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
                poses: 1,
                peak: (0., 0),
                available: Some(1 << 30),
                checkpoint_bytes: 0,
                cache: "Off".into(),
                repairable: false,
                encoder: "H.264".into(),
                fallback: None,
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
    s.inspect.show_loupe = true;
    let _ = draw(&mut s);
    let output = draw(&mut s);
    assert!(s.inspect.loupes[0].texture.is_some());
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

#[cfg(test)]
mod test_inspector;

#[cfg(test)]
include!("output/audit_inspector.rs");

#[cfg(test)]
include!("output/audit_vreport.rs");
