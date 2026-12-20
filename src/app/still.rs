use super::*;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::atomic::AtomicUsize;

pub(super) struct Progress {
    current: AtomicU64,
    rows: AtomicUsize,
    height: usize,
}

pub(super) struct Settings {
    pub source: Option<RenderJob>,
    pub progress: Option<Arc<Progress>>,
    edge: usize,
    format: usize,
    portrait: bool,
    alignment: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            source: None,
            progress: None,
            edge: 7680,
            format: 0,
            portrait: false,
            alignment: 0.5,
        }
    }
}

impl Settings {
    pub fn cancel(&self) {
        if let Some(progress) = &self.progress {
            progress.current.store(0, Ordering::Relaxed);
        }
    }
}

// Fixed resolution prioritises spatial detail. Keep the requested sample
// count for strip-based PNG and video exports.
pub(super) fn fitting_samples(w: usize, h: usize, wanted: usize, blend: bool) -> usize {
    let per_sample = w.max(1) * h.max(1) * 4 * if blend { 2 } else { 1 };
    (1..=wanted)
        .rev()
        .find(|n| n * n <= (384 << 20) / per_sample)
        .unwrap_or(1)
}

// Allow 384 MiB of samples per live job, including both sides of a crossfade.
// The colour worker may still be consuming the previous generation.
pub(super) fn preview_size(
    width: f32,
    height: f32,
    side: usize,
    samples: usize,
    blend: bool,
) -> (usize, usize) {
    let samples = samples.max(1);
    let pixels = (384 << 20) / (4 * samples * samples * if blend { 2 } else { 1 });
    let pixels = pixels.min(7680 * 4320);
    let scale = (side as f32 / width.max(height))
        .min((pixels as f32 / (width * height)).sqrt())
        .min(1.);
    let mut x = (width * scale).round().max(1.) as usize;
    let mut y = (height * scale).round().max(1.) as usize;
    if x >= y {
        x = x.min(pixels / y);
    } else {
        y = y.min(pixels / x);
    }
    (x, y)
}

pub(super) fn diagnostics(
    [w, h]: [f32; 2],
    (x, y): (usize, usize),
    side: usize,
    samples: usize,
    blend: bool,
    moving: bool,
    aspect: f32,
) -> String {
    let cap = (384usize << 20) / (4 * samples * samples * if blend { 2 } else { 1 });
    let reason = if x == side || y == side {
        if moving {
            "navigation limit"
        } else if side < 7680 {
            "graphics texture limit"
        } else {
            "7680 pixel edge limit"
        }
    } else if x as f32 + 0.5 < w || y as f32 + 0.5 < h {
        if cap < 7680 * 4320 {
            "384 MiB sample budget"
        } else {
            "33.18 MP pixel limit"
        }
    } else {
        "requested size"
    };
    format!(
        "Requested {w:.0} × {h:.0}  ·  Target {x} × {y}\n{samples}×{samples} samples  ·  Camera {aspect:.4}∶1  ·  {reason}{}",
        if blend {
            "  ·  two frames blended"
        } else {
            ""
        }
    )
}

fn dimensions([w, h]: [usize; 2], edge: usize) -> [usize; 2] {
    let longest = w.max(h);
    let mut size = [w, h].map(|n| ((n * edge + longest / 2) / longest).max(1));
    // For very narrow images a single rounded row can lose a large
    // fraction of the field. Fit whole short-side pixels inside the limit.
    let short = w.min(h);
    if short > 0 && short * edge < longest * 64 && edge * short >= longest {
        let rows = short * edge / longest;
        size = [w, h].map(|n| (n * rows + short / 2) / short);
    }
    size
}

pub(super) fn inspector_pixels(frame: &colour_worker::Frame, limit: usize) -> egui::ColorImage {
    let [w, h] = frame.size;
    if w.max(h) <= limit {
        return egui::ColorImage::from_rgba_unmultiplied(frame.size, &frame.rgba);
    }
    // Only the texture is reduced. Save and compare use all original pixels.
    let longest = w.max(h);
    let [width, height] = frame
        .size
        .map(|n| ((n * limit.max(1) + longest / 2) / longest).max(1));
    let pixels = (0..width * height)
        .map(|i| {
            let x = ((i % width) * 2 + 1) * w / (2 * width);
            let y = ((i / width) * 2 + 1) * h / (2 * height);
            let j = (y * w + x) * 4;
            Color32::from_rgb(frame.rgba[j], frame.rgba[j + 1], frame.rgba[j + 2])
        })
        .collect();
    egui::ColorImage::new([width, height], pixels)
}

const FORMATS: [(&str, [usize; 2]); 7] = [
    ("View", [0, 0]),
    ("Square", [1, 1]),
    ("5:4", [5, 4]),
    ("4:3", [4, 3]),
    ("3:2", [3, 2]),
    ("A-series", [420, 297]),
    ("16:9", [16, 9]),
];

#[derive(Clone, Copy)]
struct Crop {
    // In units of the original image height, with positive Y pointing up.
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Crop {
    fn new(source: [usize; 2], target: [usize; 2], alignment: f32) -> Self {
        let from = source[0] as f64 / source[1] as f64;
        let to = target[0] as f64 / target[1] as f64;
        let width = (to / from).min(1.);
        let height = (from / to).min(1.);
        let delta = f64::from(alignment) - 0.5;
        Self {
            x: delta * (1. - width) * from,
            y: -delta * (1. - height),
            width,
            height,
        }
    }

    fn apply(self, view: &mut View, custom: bool) -> Result<(), String> {
        let zoom = view.zoom - self.height.log10();
        if zoom > if custom { MAX_FORMULA_ZOOM } else { MAX_ZOOM } {
            return Err(
                "The crop exceeds the zoom limit. Zoom out or choose a taller format.".into(),
            );
        }
        let span = view.span();
        let [dx, dy] = view.lens.map(self.x * span, self.y * span);
        if (view.re.to_f64() + dx).abs() >= 1_000_000.
            || (view.im.to_f64() + dy).abs() >= 1_000_000.
        {
            return Err("The print crop would move outside the coordinate range.".into());
        }
        view.translate(dx, dy);
        view.zoom = zoom;
        Ok(())
    }

    fn draw(self, ui: &mut egui::Ui, texture: &TextureHandle, aspect: [usize; 2]) {
        let size = Vec2::new(aspect[0] as f32, aspect[1] as f32);
        let size = size * (258. / size.x).min(123. / size.y);
        let (area, _) = ui.allocate_exact_size(Vec2::new(265., size.y), egui::Sense::hover());
        let image = egui::Rect::from_center_size(area.center(), size);
        let centre = image.center() + Vec2::new(self.x as f32, -self.y as f32) * image.height();
        let crop = egui::Rect::from_center_size(
            centre,
            size * Vec2::new(self.width as f32, self.height as f32),
        );
        let painter = ui.painter();
        let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
        painter.image(texture.id(), image, uv, Color32::from_gray(65));
        painter
            .with_clip_rect(crop)
            .image(texture.id(), image, uv, Color32::WHITE);
        painter.rect_stroke(
            crop,
            0,
            egui::Stroke::new(1.5, ui.visuals().hyperlink_color),
            egui::StrokeKind::Inside,
        );
    }
}

impl Studio {
    pub(super) fn png_controls(&mut self, ui: &mut egui::Ui) {
        if let Some(progress) = &self.still.progress {
            let percent = 100 * progress.rows.load(Ordering::Relaxed) / progress.height;
            if ui
                .button(format!("PNG {percent}% ×"))
                .on_hover_text("Cancel PNG export")
                .clicked()
            {
                self.still.cancel();
            }
            return;
        }
        super::menu::popup(ui, Mark::Image, "PNG", 338., |ui| {
            ui.set_min_width(265.);
            let Some(frame) = self.png_frame().cloned() else {
                ui.label(if self.png_worker.is_some() {
                    "Saving PNG…"
                } else {
                    "Pause playback and wait for the finished preview."
                });
                return;
            };
            let [w, h] = frame.size;
            let quick = ui
                .add(Mark::Save.row(format!("Save displayed image · {w} × {h}")))
                .clicked();
            ui.separator();
            ui.strong("High-resolution PNG");
            if ui
                .selectable_label(
                    self.still.edge == 7680
                        && FORMATS[self.still.format].1 == [16, 9]
                        && !self.still.portrait,
                    "8K UHD · 7680 × 4320",
                )
                .on_hover_text("Use a centred 16∶9 crop. Adjust the alignment below.")
                .clicked()
            {
                self.still.edge = 7680;
                self.still.format = FORMATS.iter().position(|f| f.1 == [16, 9]).unwrap();
                self.still.portrait = false;
                self.still.alignment = 0.5;
            }
            ui.label("Longest side in pixels");
            ui.horizontal(|ui| {
                for (label, edge) in [("4K", 3840), ("8K", 7680), ("12K", 11520), ("16K", 15360)] {
                    ui.selectable_value(&mut self.still.edge, edge, label);
                }
            });
            ui.add(egui::Slider::new(&mut self.still.edge, 256..=16384));
            let aspect = if self.timeline.preview {
                [
                    self.video_options.width as usize,
                    self.video_options.height as usize,
                ]
            } else {
                self.canvas_size.unwrap_or(frame.size)
            };
            ui.label("Print aspect ratio");
            for row in [&[0, 1, 5][..], &[2, 3, 4, 6][..]] {
                ui.horizontal(|ui| {
                    for &index in row {
                        if ui
                            .selectable_value(&mut self.still.format, index, FORMATS[index].0)
                            .clicked()
                        {
                            self.still.alignment = 0.5;
                        }
                    }
                });
            }
            let mut ratio = FORMATS[self.still.format].1;
            let print = self.still.format != 0;
            if !print {
                ratio = aspect;
            } else if ratio[0] != ratio[1]
                && ui
                    .checkbox(&mut self.still.portrait, "Portrait")
                    .on_hover_text("Swap width and height")
                    .changed()
            {
                self.still.alignment = 0.5;
            }
            if print && self.still.portrait {
                ratio.swap(0, 1);
            }
            let [width, height] = dimensions(ratio, self.still.edge);
            let mut crop = Crop::new(
                aspect,
                if print { [width, height] } else { aspect },
                self.still.alignment,
            );
            if print {
                if crop.width < 1. || crop.height < 1. {
                    ui.horizontal(|ui| {
                        let horizontal = crop.width < 1.;
                        ui.label(if horizontal { "Left" } else { "Top" });
                        ui.add(
                            egui::Slider::new(&mut self.still.alignment, 0.0..=1.0)
                                .show_value(false),
                        );
                        ui.label(if horizontal { "Right" } else { "Bottom" });
                    });
                    crop = Crop::new(aspect, [width, height], self.still.alignment);
                }
                if let Some(texture) = &self.texture {
                    crop.draw(ui, texture, aspect);
                }
                ui.small(format!(
                    "At 300 dpi · {:.1} × {:.1} cm",
                    width as f64 * 2.54 / 300.,
                    height as f64 * 2.54 / 300.
                ));
            } else {
                ui.small("Keeps the preview aspect ratio and antialiasing.");
            }
            ui.small("Saves to Pictures / GenBrot.");
            let high = ui
                .add(Mark::Download.row(format!("Render and save · {width} × {height}")))
                .clicked();
            if !(quick || high) {
                return;
            }
            ui.close();
            let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
            else {
                self.png_status = "Couldn't save PNG. Home folder unavailable.".into();
                return;
            };
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = Path::new(&home)
                .join("Pictures")
                .join("GenBrot")
                .join(format!("genbrot-{stamp}.png"));
            if quick {
                self.start_png(frame, path);
            } else if let Some(mut job) = self
                .still
                .source
                .clone()
                .filter(|j| j.request.generation == frame.generation)
            {
                if print {
                    let result = crop
                        .apply(&mut job.request.view, job.request.formula.is_some())
                        .and_then(|()| {
                            if let Some((view, formula, _)) = &mut job.fade {
                                crop.apply(view, formula.is_some())?;
                            }
                            Ok(())
                        });
                    if let Err(message) = result {
                        self.png_status = message;
                        return;
                    }
                }
                job.request.camera_aspect = (!print).then(|| aspect[0] as f64 / aspect[1] as f64);
                job.request.width = width;
                job.request.height = height;
                job.request.generation = 1;
                let progress = Arc::new(Progress::new(height));
                self.still.progress = Some(progress.clone());
                let colours = frame.colours.clone();
                let first = frame.first_colours.clone();
                self.write_png(path, move |path| {
                    render_png(path, &job, &colours, first.as_ref(), &progress)
                });
            }
        });
    }
}

impl Progress {
    fn new(height: usize) -> Self {
        Self {
            current: AtomicU64::new(1),
            rows: AtomicUsize::new(0),
            height,
        }
    }
}

fn render_png(
    path: &Path,
    job: &RenderJob,
    colours: &ColourSettings,
    first_colours: Option<&ColourSettings>,
    progress: &Progress,
) -> Result<(), String> {
    let req = &job.request;
    req.check_precision()?;
    let first = job.fade.as_ref().map(|(view, formula, weight)| {
        (
            RenderRequest {
                view: view.clone(),
                formula: formula.clone(),
                ..req.clone()
            },
            *weight,
        )
    });
    if let Some((request, _)) = &first {
        request.check_precision()?;
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), req.width as u32, req.height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    let mut stream = writer
        .stream_writer_with_size(128 * 1024)
        .map_err(|e| e.to_string())?;
    // Use local sample indices in each strip, even for > 2^32 samples in total.
    let rows_per_strip = fractal::strip_height(req.width, req.samples);
    let main = fractal::RowRenderer::new(job.backend, req, &progress.current);
    let blend = first.as_ref().map(|(request, weight)| {
        (
            fractal::RowRenderer::new(job.backend, request, &progress.current),
            *weight,
        )
    });
    for start in (0..req.height).step_by(rows_per_strip) {
        let end = (start + rows_per_strip).min(req.height);
        let strip = |renderer: &fractal::RowRenderer<'_>,
                     palette: &ColourSettings|
         -> Result<Vec<u8>, String> {
            let image = renderer.render(start..end, false).ok_or("Cancelled")?;
            Ok(fractal::colourise_rows(&image, palette, start, req.height))
        };
        let mut rgba = strip(&main, colours)?;
        if let Some((first, weight)) = &blend {
            let pixels = strip(first, first_colours.ok_or("Missing blend colours")?)?;
            video::blend(&mut rgba, &pixels, *weight);
        }
        stream.write_all(&rgba).map_err(|e| e.to_string())?;
        progress.rows.store(end, Ordering::Relaxed);
    }
    stream.finish().map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    if progress.current.load(Ordering::Relaxed) == 0 {
        return Err("Cancelled".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(backend: Backend) -> RenderJob {
        RenderJob {
            tiles: None,
            coarse_pass: false,
            backend,
            fade: None,
            request: RenderRequest {
                camera_aspect: None,
                generation: 1,
                width: 129,
                height: 523,
                max_iterations: 64,
                samples: 2,
                formula: None,
                view: View::default(),
            },
        }
    }

    #[test]
    fn sizes_preserve_aspect_and_bound_preview_work() {
        assert_eq!(dimensions([1920, 1080], 15360), [15360, 8640]);
        assert_eq!(dimensions([500, 1000], 16384), [8192, 16384]);
        assert_eq!(preview_size(7680., 4320., 8192, 1, false), (7680, 4320));
        assert_eq!(fitting_samples(7680, 4320, 8, true), 1);
        assert_eq!(fitting_samples(3840, 2160, 8, false), 3);
        assert_eq!(fitting_samples(3840, 2160, 2, true), 2);
        assert_eq!(preview_size(3840., 2160., 2048, 1, false), (2048, 1152));
        let (w, h) = preview_size(7680., 4320., 8192, 8, true);
        assert!(w * h * 64 * 8 <= 385 << 20);
    }

    #[test]
    fn inspecting_large_frame_retains_full_png() {
        let frame = colour_worker::Frame {
            generation: 1,
            time: None,
            preview: false,
            size: [3840, 64],
            rgba: vec![255; 3840 * 64 * 4],
            colours: ColourSettings::default(),
            first_colours: None,
        };
        assert_eq!(inspector_pixels(&frame, 2048).resolution(), [2048, 34]);
        assert_eq!(frame.size, [3840, 64]);
        assert_eq!(frame.rgba.len(), 3840 * 64 * 4);
    }

    #[test]
    fn portrait_and_landscape_crop_match_the_requested_field() {
        let source = [1600, 900];
        let crop = Crop::new(source, [600, 900], 0.);
        let mut view = View::default();
        let original = view.clone();
        crop.apply(&mut view, false).unwrap();
        assert_eq!(view.zoom, original.zoom);
        let before = original.re.to_f64() - original.span() * 1600. / 1800.;
        let after = view.re.to_f64() - view.span() * 600. / 1800.;
        assert!((before - after).abs() < 1e-12);
        let crop = Crop::new([1000, 1000], [1600, 800], 1.);
        let mut view = View::default();
        crop.apply(&mut view, false).unwrap();
        assert!((view.span() - original.span() / 2.).abs() < 1e-12);
        assert!((view.im.to_f64() - view.span() / 2. + original.span() / 2.).abs() < 1e-12);
        view.zoom = MAX_FORMULA_ZOOM;
        assert!(crop.apply(&mut view, true).is_err());
    }

    #[test]
    fn rotated_print_crop_keeps_the_selected_centre() {
        let mut c = crate::cinema::Camera::default();
        c.axes[0] = 90.;
        let mut view = View::default().with_camera(&c);
        Crop::new([200, 100], [100, 100], 0.)
            .apply(&mut view, false)
            .unwrap();
        assert!((view.re.to_f64() + 0.5).abs() < 1e-12);
        assert!((view.im.to_f64() + view.span() * 0.5).abs() < 1e-12);
    }
    fn check_tiles(backend: Backend) {
        let mut job = job(backend);
        let mut first = View::default();
        first.zoom_at(0.25, 0., 0.);
        job.fade = Some((first, None, 0.4));
        let mut colours = ColourSettings::default();
        colours.camera.axes[..3].copy_from_slice(&[23., -19., 1.2]);
        job.request.view.lens = colours.camera.lens(None);
        colours.effects.enabled = true;
        colours.effects.levels.fill(0.47);
        colours.effects.frame = 11;
        let other = ColourSettings {
            phase: 0.33,
            ..colours.clone()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.png");
        let progress = Progress::new(job.request.height);
        render_png(&path, &job, &colours, Some(&other), &progress).unwrap();
        let (rendered, fade) = job.render(&job.request, &progress.current, false).unwrap();
        if backend == Backend::Gpu {
            assert!(
                rendered.renderer.starts_with("GPU"),
                "{}",
                rendered.renderer
            );
        }
        let mut expected = fractal::colourise(&rendered, &colours);
        let (source, weight) = fade.unwrap();
        video::blend(&mut expected, &fractal::colourise(&source, &other), weight);
        let actual = image::open(path).unwrap().into_rgba8().into_raw();
        assert_eq!(actual.len(), expected.len());
        assert!(actual == expected);
    }

    #[test]
    fn cpu_strips_match_full_blended_render() {
        check_tiles(Backend::Cpu);
    }
    #[test]
    #[ignore = "requires a compute adapter"]
    fn gpu_strips_match_full_blended_render() {
        check_tiles(Backend::Gpu);
    }

    #[test]
    fn cancelled_or_failed_png_preserves_existing_destination() {
        let ctx = egui::Context::default();
        let mut studio = Studio::with_context(&ctx);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("original.png");
        std::fs::write(&path, b"original").unwrap();
        studio.write_png(path.clone(), |temp| {
            std::fs::write(temp, b"partial").unwrap();
            Err("Write failed".into())
        });
        assert!(studio.png_worker.take().unwrap().join().unwrap().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        let progress = Progress::new(523);
        progress.current.store(0, Ordering::Relaxed);
        let result = render_png(
            &dir.path().join("cancel.png"),
            &job(Backend::Cpu),
            &ColourSettings::default(),
            None,
            &progress,
        );
        assert_eq!(result.unwrap_err(), "Cancelled");
    }

    #[test]
    fn extreme_aspects_use_the_video_field_and_inactive_blends_do_not_cost_pixels() {
        assert_eq!(dimensions([7680, 64], 300), [240, 2]);
        assert_eq!(dimensions([64, 7680], 300), [2, 240]);
        let mut job = job(Backend::Cpu);
        job.request.width = 180;
        job.request.height = 2;
        job.request.camera_aspect = Some(120.);
        assert_eq!(job.request.x_scale(), 120. / 90.);
        let options = VideoOptions {
            blend_frames: 1,
            ping_pong: true,
            ..Default::default()
        };
        assert_eq!(
            preview_size(
                3840.,
                2160.,
                7680,
                8,
                options.blend_weight(options.timing().last_frame()) > 0.
            ),
            (1671, 941)
        );
    }
}
