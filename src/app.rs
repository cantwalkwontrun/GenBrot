mod appearance;
mod colour_worker;
use appearance::{Appearance, Theme};
mod editing;
mod formula_editor;
mod formula_generator;
mod gallery;
mod output;
mod project_files;
#[cfg(test)]
mod regression;
mod timeline_editor;

use crate::fixed::Fixed;
use crate::formula::{Formula, JULIA, MAX_FORMULA_ZOOM};
use crate::fractal::{
    self, BASE_SPAN, Backend, ColourSettings, MAX_ZOOM, Palette, RenderRequest, Rendered, View,
};
use crate::presets::{self, UserPreset};
use crate::project::{Project, SavedView};
use crate::timeline::{MAX_FPS, MAX_SECONDS, SavedTimeline, Timing};
use crate::video::{self, Encoder, VideoControl, VideoOptions, VideoRequest};
use eframe::egui::{self, Color32, RichText, Sense, TextureHandle, TextureOptions, Vec2};
use formula_editor::FormulaEditor;
use gallery::{Choice as GalleryChoice, Gallery, GalleryAction, Scene as GalleryScene};
use project_files::ProjectFiles;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use timeline_editor::TimelineEditor;

enum VideoEvent {
    Progress(video::ExportProgress),
    Finished(Result<std::path::PathBuf, String>),
    Estimate(Result<String, String>),
    Checked(Result<Box<output::CheckedJob>, String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VideoJob {
    Export,
    Draft,
    Estimate,
}

struct ActiveVideo {
    worker: std::thread::JoinHandle<()>,
    control: Arc<VideoControl>,
    receiver: mpsc::Receiver<VideoEvent>,
    resumable: bool,
    job: VideoJob,
}

#[cfg(test)]
const ACCENT: Color32 = Color32::from_rgb(242, 202, 146);
const TEXT_DIM: Color32 = Color32::from_rgb(185, 190, 209);

// Sample locations published with Divetoxx/Mandelbrot v6.1.0.
const UPSTREAM_LOCATIONS: [(&str, &str, f64); 9] = [
    (
        "-1.74919762896578937419423768162729211653261585574161734756645570271259437106847945278504682550816934045282325615313706",
        "-0.0000004253077715244042272585501215924940115095651514128365051648578746521975467051762910002043554114332125868777767",
        1.34e-113_f64,
    ),
    (
        "-0.843233764530751513324611730003844788663891317894291476942",
        "0.223818041558069959139898295480311440395574821870538878074",
        2.66e-52_f64,
    ),
    (
        "-0.12702288604303376058504940552835636145639339878096842408417373730142",
        "-0.98728474138900681012772182210671973643707041031463043446236865072278",
        6.18e-64_f64,
    ),
    (
        "-1.028457781372052547774824579171003431968291180173",
        "0.361463930751890432883338309925137437795829478445",
        1.54e-44_f64,
    ),
    (
        "-0.15442839513456910831154037876308585555456272675929093923317736690951731706018",
        "-1.03085800899712293654735752953096561393078350295040719413811301714488479775376",
        6.69e-70_f64,
    ),
    (
        "-1.74994586497557459407526067070056751381831316047338915106921726371136286375",
        "-0.00000008520885396046443347319097254729494707689652166633384350446916846",
        2.76e-67_f64,
    ),
    (
        "-1.768734266427178735337849504695613297946494032527666292312769508676679575046087006188446",
        "-0.002008246336654891835199759666252538248655744929468663849355283252270560968554332442648",
        3.6e-82_f64,
    ),
    (
        "-1.7684538941684279965672180902693633805524885391481728037381829239312684040868602418851364617696621297501116153932475975042197615101826952900630450552523246829147523794234324149620578050685312315",
        "-0.001976777233184135822412046752535357155984939730818282953557060957214685953353695374627966510869788729724534731426418901577585510105850055875080404252098443136091208998361862693990596739274884",
        5.5e-178_f64,
    ),
    (
        "-1.791959621773670199982760290285134234720014667536718700097404243921192099290972859161932776655100830775456601605748473596722",
        "-0.000000023312033691689496911167858499844017387094859770101206660096067118261881158755536315752503308095675592884423100285669",
        3.44e-119_f64,
    ),
];
const UPSTREAM_ITERATIONS: [u32; 9] = [
    30_000, 45_000, 60_000, 20_000, 40_000, 50_000, 40_000, 100_000, 180_000,
];

pub fn upstream_preset(index: usize) -> View {
    let (real, imaginary, size) = UPSTREAM_LOCATIONS[index];
    View {
        re: Fixed::parse(real).expect("valid upstream real coordinate"),
        im: Fixed::parse(imaginary).expect("valid upstream imaginary coordinate"),
        zoom: (BASE_SPAN / size).log10(),
    }
}

pub fn deep_preset() -> View {
    upstream_preset(0)
}
pub fn deep_preset_two() -> View {
    upstream_preset(1)
}

pub struct Studio {
    appearance: Appearance,
    appearance_saved: Appearance,
    appearance_retry: Option<Instant>,
    zoom_drag_range: Option<f64>,
    ornament: Option<TextureHandle>,
    sidebar_tab: usize,
    video_open: bool,
    view: View,
    project_files: ProjectFiles,
    #[cfg(test)]
    change_response: Option<rfd::MessageDialogResult>,
    formula: FormulaEditor,
    gallery: Gallery,
    pan_horizontal: f64,
    pan_vertical: f64,
    iterations: u32,
    quality: f32,
    backend: Backend,
    samples: usize,
    colours: ColourSettings,
    animate: bool,
    animation_speed: f32,
    last_animation: Instant,
    colour_motion: f32,
    coordinate_re: String,
    coordinate_im: String,
    coordinate_error: Option<String>,
    coordinate_dirty: bool,
    coordinate_drag_sensitivity: f64,
    selected_colour_stop: usize,
    preset_name: String,
    user_presets: Vec<UserPreset>,
    selected_preset: Option<usize>,
    preset_error: Option<String>,
    preset_load_failed: bool,
    preset_store: Option<std::path::PathBuf>,
    video_options: VideoOptions,
    video_follow_live: bool,
    video_start: Option<View>,
    video_end: Option<View>,
    timeline: TimelineEditor,
    history: editing::History,
    mapping: Option<editing::Mapping>,
    requested_timeline_time: Option<f64>,
    rendered_timeline_time: Option<f64>,
    displayed: Option<Arc<colour_worker::Frame>>,
    png_worker: Option<std::thread::JoinHandle<Result<std::path::PathBuf, String>>>,
    png_status: String,
    fast_preview: bool,
    video_status: String,
    video_progress: f32,
    active_video: Option<ActiveVideo>,
    checked: Option<Box<output::CheckedJob>>,
    inspect: output::Inspector,
    status: String,
    texture: Option<TextureHandle>,
    rendered: Option<Arc<Rendered>>,
    colour_worker: colour_worker::ColourWorker,
    render_size: (usize, usize),
    needs_render: bool,
    needs_colour: bool,
    rendering: bool,
    was_minimized: bool,
    generation: Arc<AtomicU64>,
    sender: mpsc::Sender<(Backend, RenderRequest)>,
    receiver: mpsc::Receiver<Rendered>,
}

impl Studio {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::with_context(&cc.egui_ctx)
    }

    fn with_context(ctx: &egui::Context) -> Self {
        let appearance = Appearance::load();
        appearance::install_fonts(ctx);
        appearance.theme.apply(ctx);
        let preset_store = presets::preset_path();
        let (user_presets, preset_error) = match &preset_store {
            Some(path) => match presets::load(path) {
                Ok(presets) => (presets, None),
                Err(error) => (Vec::new(), Some(format!("Could not load presets: {error}"))),
            },
            None => (
                Vec::new(),
                Some("No local settings folder is available.".into()),
            ),
        };
        let preset_load_failed = preset_error.is_some();
        let (sender, jobs) = mpsc::channel::<(Backend, RenderRequest)>();
        let (results, receiver) = mpsc::channel::<Rendered>();
        let generation = Arc::new(AtomicU64::new(0));
        let worker_generation = Arc::clone(&generation);
        let context = ctx.clone();
        std::thread::Builder::new()
            .name("mandelbrot-render".into())
            .spawn(move || {
                while let Ok(mut pending) = jobs.recv() {
                    // Coalesce rapid pointer and slider changes rather than rendering a backlog.
                    while let Ok(next) = jobs.try_recv() {
                        pending = next;
                    }
                    let (backend, job) = pending;
                    if worker_generation.load(Ordering::Relaxed) != job.generation {
                        continue;
                    }
                    let custom = job.formula.is_some();
                    let deep = !custom && job.view.zoom >= 9.0;
                    let largest = job.width.max(job.height) as f64;
                    let preview_size = if custom {
                        300.0
                    } else if deep {
                        256.0
                    } else {
                        460.0
                    };
                    let factor = (preview_size / largest).min(1.0);
                    let preview_limit = if custom {
                        128
                    } else if deep {
                        job.max_iterations.min(150_000)
                    } else {
                        1200
                    };
                    if factor < 1.0 || job.samples > 1 || job.max_iterations > preview_limit {
                        let mut preview = job.clone();
                        preview.width = ((job.width as f64 * factor).round() as usize).max(1);
                        preview.height = ((job.height as f64 * factor).round() as usize).max(1);
                        preview.samples = 1;
                        preview.max_iterations = preview.max_iterations.min(preview_limit);
                        if let Some(image) =
                            fractal::render_on(backend, &preview, &worker_generation, true)
                        {
                            if results.send(image).is_err() {
                                break;
                            }
                            context.request_repaint();
                        }
                    }
                    if let Some(image) =
                        fractal::render_on(backend, &job, &worker_generation, false)
                    {
                        if results.send(image).is_err() {
                            break;
                        }
                        context.request_repaint();
                    }
                }
            })
            .expect("could not start rendering thread");
        let mut app = Self {
            appearance,
            appearance_saved: appearance,
            appearance_retry: None,
            zoom_drag_range: None,
            ornament: None,
            sidebar_tab: 0,
            video_open: false,
            view: View::default(),
            project_files: ProjectFiles::default(),
            #[cfg(test)]
            change_response: None,
            formula: FormulaEditor::default(),
            gallery: Gallery::default(),
            pan_horizontal: 0.0,
            pan_vertical: 0.0,
            iterations: 600,
            quality: 0.8,
            backend: Backend::Cpu,
            samples: 1,
            colours: ColourSettings::default(),
            animate: false,
            animation_speed: 0.04,
            last_animation: Instant::now(),
            colour_motion: 0.0,
            coordinate_re: String::new(),
            coordinate_im: String::new(),
            coordinate_error: None,
            coordinate_dirty: false,
            coordinate_drag_sensitivity: 0.002,
            selected_colour_stop: 0,
            preset_name: String::new(),
            user_presets,
            selected_preset: None,
            preset_error,
            preset_load_failed,
            preset_store,
            video_options: VideoOptions::default(),
            video_follow_live: true,
            video_start: None,
            video_end: None,
            timeline: TimelineEditor::default(),
            history: editing::History::default(),
            mapping: None,
            requested_timeline_time: None,
            rendered_timeline_time: None,
            displayed: None,
            png_worker: None,
            png_status: String::new(),
            fast_preview: false,
            video_status: String::new(),
            video_progress: 0.0,
            active_video: None,
            checked: None,
            inspect: output::Inspector::default(),
            status: "Preparing first view".into(),
            texture: None,
            rendered: None,
            colour_worker: colour_worker::ColourWorker::new(ctx),
            render_size: (0, 0),
            needs_render: true,
            needs_colour: false,
            rendering: false,
            was_minimized: false,
            generation,
            sender,
            receiver,
        };
        app.sync_coordinates();
        app.project_files
            .begin(None, &app.project_snapshot(), false);
        app
    }

    fn coordinate_text(value: &Fixed) -> String {
        let display = value.decimal(225);
        let short = display.trim_end_matches('0').trim_end_matches('.');
        if Fixed::parse(short).as_ref() == Ok(value) {
            short.to_owned()
        } else {
            value.storage_decimal()
        }
    }

    fn sync_coordinates(&mut self) {
        self.coordinate_re = Self::coordinate_text(&self.view.re);
        self.coordinate_im = Self::coordinate_text(&self.view.im);
        self.coordinate_error = None;
        self.coordinate_dirty = false;
    }

    fn sync_coordinates_if_clean(&mut self) {
        if !self.coordinate_dirty {
            self.sync_coordinates();
        }
    }

    fn apply_coordinate_inputs(&mut self) -> bool {
        match (
            Fixed::parse(&self.coordinate_re),
            Fixed::parse(&self.coordinate_im),
        ) {
            (Ok(re), Ok(im))
                if re.to_f64().abs() < 1_000_000.0 && im.to_f64().abs() < 1_000_000.0 =>
            {
                self.view.re = re;
                self.view.im = im;
                self.reset_pan_sliders();
                self.needs_render = true;
                self.sync_coordinates();
                true
            }
            (Err(error), _) | (_, Err(error)) => {
                self.coordinate_error = Some(error.into());
                false
            }
            _ => {
                self.coordinate_error = Some("Coordinates must be within ±1,000,000.".into());
                false
            }
        }
    }

    fn drag_coordinate(&mut self, real: bool, delta_points: f64) {
        if self.coordinate_dirty && !self.apply_coordinate_inputs() {
            return;
        }
        let amount = delta_points * self.coordinate_drag_sensitivity;
        if amount != 0.0 {
            if real {
                self.pan_by_slider(amount, 0.0);
            } else {
                self.pan_by_slider(0.0, amount);
            }
        }
    }

    fn pan_by_slider(&mut self, horizontal: f64, vertical: f64) {
        let span = self.view.span();
        self.view.translate(horizontal * span, vertical * span);
        self.needs_render = true;
        self.sync_coordinates_if_clean();
    }

    fn reset_pan_sliders(&mut self) {
        self.pan_horizontal = 0.0;
        self.pan_vertical = 0.0;
    }

    fn zoom_limit(&self) -> f64 {
        if self.formula.enabled {
            MAX_FORMULA_ZOOM
        } else {
            MAX_ZOOM
        }
    }

    fn formula_controls(&mut self, ui: &mut egui::Ui) {
        let changes = self.formula.show(ui);
        if let Some(settings) = changes.replacement {
            self.replace_formula(settings, None);
            return;
        }
        if self.formula.enabled && !self.timeline.tracks.is_empty() {
            let pos = self.timeline.preview_position(self.video_timing());
            for parameter in self.formula.parameters() {
                if let Some(value) = self
                    .timeline
                    .tracks
                    .track(&parameter.name)
                    .and_then(|track| track.sample(pos))
                {
                    ui.colored_label(
                        self.appearance.theme.accent(),
                        format!("◆ {}   ·   frame value {value:.12}", parameter.name),
                    )
                    .on_hover_text("Keyframes override this live slider in preview and export.");
                }
            }
            if ui.button("Remap keyframes…").clicked() {
                self.map_current();
            }
        }
        if changes.reset_view {
            self.timeline.preview = false;
            self.timeline.pause();
            self.view = View {
                re: Fixed::zero(),
                ..View::default()
            };
            self.reset_pan_sliders();
            self.sync_coordinates_if_clean();
        } else if self.view.zoom > self.zoom_limit() {
            self.view.zoom = self.zoom_limit();
            self.reset_pan_sliders();
        }
        if changes.render {
            self.timeline.clear_selection();
            self.needs_render = true;
            if !self.formula.can_render() {
                self.timeline.pause();
                self.generation.fetch_add(1, Ordering::Relaxed);
                self.rendering = false;
            }
        }
    }

    fn gallery_scene(&self) -> Result<GalleryScene, String> {
        let (formula, view) = if self.formula.enabled {
            self.formula.active().map_err(str::to_owned)?;
            (self.formula.draft(), self.view.clone())
        } else {
            (
                JULIA.settings(),
                View {
                    re: Fixed::zero(),
                    ..View::default()
                },
            )
        };
        let mut colours = self.colours.clone();
        colours.phase = (colours.phase + self.colour_motion).rem_euclid(1.0);
        Ok(GalleryScene {
            formula,
            view,
            colours,
        })
    }

    fn apply_gallery_choice(&mut self, choice: GalleryChoice) {
        self.replace_formula(choice.scene.formula.clone(), Some(choice));
    }

    fn use_gallery_scene(&mut self, choice: GalleryChoice) {
        self.timeline.clear_selection();
        self.formula.load(Some(choice.scene.formula));
        self.view = choice.scene.view;
        self.colours = choice.scene.colours;
        self.selected_colour_stop = 0;
        self.colour_motion = 0.0;
        self.timeline.pause();
        self.timeline.preview = false;
        self.reset_pan_sliders();
        self.sync_coordinates_if_clean();
        self.needs_render = true;
        self.needs_colour = true;
    }

    fn save_gallery_choice(&mut self, choice: GalleryChoice) {
        let base_name = choice.name();
        let mut name = base_name.clone();
        let mut suffix = 1;
        while self
            .user_presets
            .iter()
            .any(|preset| preset.name.eq_ignore_ascii_case(&name))
        {
            suffix += 1;
            name = format!("{base_name} ({suffix})");
        }
        let result = (|| {
            let path = self
                .preset_store
                .as_ref()
                .ok_or("No local settings folder is available.")?;
            if self.preset_load_failed {
                return Err(self
                    .preset_error
                    .clone()
                    .unwrap_or_else(|| "Presets could not be loaded.".into()));
            }
            let preset = UserPreset {
                name: name.clone(),
                real: choice.scene.view.re.storage_decimal(),
                imaginary: choice.scene.view.im.storage_decimal(),
                zoom: choice.scene.view.zoom,
                iterations: self.iterations,
                samples: self.samples,
                quality: self.quality,
                colours: choice.scene.colours,
                animation_speed: self.animation_speed,
                formula: Some(choice.scene.formula),
                timeline: None,
            };
            let updated = presets::change(path, presets::Change::Add(&preset))?;
            self.selected_preset = Some(updated.len() - 1);
            self.user_presets = updated;
            self.preset_error = None;
            Ok(())
        })();
        self.gallery.status = match result {
            Ok(()) => format!("Saved {name} to My saved presets."),
            Err(error) => format!("Could not save preset: {error}"),
        };
    }

    fn preset(&mut self, name: &str) {
        self.timeline.clear_selection();
        self.formula.enabled = false;
        self.timeline.preview = false;
        self.timeline.pause();
        self.view = match name {
            "Seahorse valley" => View {
                re: Fixed::parse("-0.743643887037151").unwrap(),
                im: Fixed::parse("0.131825904205330").unwrap(),
                zoom: 3.0,
            },
            "Elephant valley" => View {
                re: Fixed::parse("0.282").unwrap(),
                im: Fixed::parse("0.01").unwrap(),
                zoom: 1.2,
            },
            _ => View::default(),
        };
        self.iterations = if self.view.zoom > 20.0 { 30_000 } else { 600 };
        self.reset_pan_sliders();
        self.needs_render = true;
        self.sync_coordinates_if_clean();
    }

    fn select_upstream_preset(&mut self, index: usize) {
        self.timeline.clear_selection();
        self.formula.enabled = false;
        self.timeline.preview = false;
        self.timeline.pause();
        self.view = upstream_preset(index);
        self.iterations = UPSTREAM_ITERATIONS[index];
        self.reset_pan_sliders();
        self.needs_render = true;
        self.sync_coordinates_if_clean();
    }

    fn schedule(&mut self, width: usize, height: usize) {
        if width == 0 || height == 0 {
            return;
        }
        let Ok(formula) = self.formula.active() else {
            return;
        };
        self.render_size = (width, height);
        self.fast_preview = self.timeline.is_moving();
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let (view, formula, max_iterations, samples) = if self.timeline.preview {
            let video = self.video_request(formula);
            let position = self.timeline.preview_position(video.timing());
            self.requested_timeline_time = Some(video.timing().seconds_at(position));
            if !video.camera_within_formula_limit() {
                self.timeline.pause();
                self.status =
                    "A camera capture is too deep for this formula. Clear it in Video Export."
                        .into();
                self.rendering = false;
                self.needs_render = false;
                return;
            }
            let (view, formula) = video.geometry_at(position);
            let iterations = video.options.iterations;
            let detail = if !self.fast_preview {
                (iterations, video.options.samples)
            } else if formula.is_none() && view.zoom >= 9.0 {
                (iterations.min(150_000), 1)
            } else {
                (iterations.min(128), 1)
            };
            (view, formula, detail.0, detail.1)
        } else {
            self.requested_timeline_time = None;
            (self.view.clone(), formula, self.iterations, self.samples)
        };
        let job = RenderRequest {
            generation,
            view,
            formula,
            width,
            height,
            max_iterations,
            samples,
        };
        if let Err(message) = job.check_precision() {
            self.timeline.pause();
            self.status = message;
            self.rendering = false;
            self.needs_render = false;
            return;
        }
        if self.sender.send((self.backend, job)).is_ok() {
            self.rendering = true;
            self.status = "Rendering preview…".into();
        } else {
            self.rendering = false;
            self.status = "Render worker stopped".into();
        }
        self.needs_render = false;
    }

    fn receive(&mut self) {
        while let Ok(image) = self.receiver.try_recv() {
            if image.generation != self.generation.load(Ordering::Relaxed) {
                continue;
            }
            self.rendering = image.preview;
            self.status = if image.preview {
                format!("{} · refining detail…", image.renderer)
            } else {
                format!(
                    "{} × {} · {:.2} s · {}",
                    image.width,
                    image.height,
                    image.elapsed.as_secs_f32(),
                    image.renderer
                )
            };
            self.rendered = Some(Arc::new(image));
            self.rendered_timeline_time = self.requested_timeline_time;
            self.needs_colour = true;
        }
    }

    fn image_colours(&self) -> ColourSettings {
        self.rendered_timeline_time.map_or_else(
            || {
                let mut colours = self.colours.clone();
                colours.phase = (colours.phase + self.colour_motion).rem_euclid(1.0);
                colours
            },
            |seconds| video::colour_at(&self.colours, self.video_options.colour_speed, seconds),
        )
    }

    fn update_texture(&mut self, context: &egui::Context) {
        if let Some((frame, colour_image)) = self.colour_worker.poll()
            && self.rendered.as_ref().is_some_and(|latest| {
                (latest.generation == frame.generation && latest.preview == frame.preview)
                    || self.timeline.is_moving()
            })
        {
            self.displayed = Some(Arc::new(frame));
            match &mut self.texture {
                Some(texture) => texture.set(colour_image, TextureOptions::LINEAR),
                None => {
                    self.texture = Some(context.load_texture(
                        "mandelbrot",
                        colour_image,
                        TextureOptions::LINEAR,
                    ))
                }
            }
        }
        if self.needs_colour
            && !self.colour_worker.busy
            && let Some(image) = &self.rendered
        {
            self.colour_worker.submit(
                Arc::clone(image),
                self.image_colours(),
                self.rendered_timeline_time,
            );
            self.needs_colour = false;
        }
    }

    fn png_frame(&self) -> Option<&Arc<colour_worker::Frame>> {
        self.displayed.as_ref().filter(|frame| {
            self.png_worker.is_none()
                && !self.timeline.is_moving()
                && !self.fast_preview
                && !self.rendering
                && !self.needs_render
                && self.formula.can_render()
                && !frame.preview
                && frame.generation == self.generation.load(Ordering::Relaxed)
                && self.timeline.preview == frame.time.is_some()
        })
    }

    fn export(&mut self) {
        let Some(frame) = self.png_frame().cloned() else {
            return;
        };
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
        let Some(home) = home else {
            self.png_status = "Couldn't save PNG. Home folder unavailable.".into();
            return;
        };
        let folder = std::path::PathBuf::from(home)
            .join("Pictures")
            .join("Mandelbrot Studio");
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        self.start_png(frame, folder.join(format!("mandelbrot-{stamp}.png")));
    }

    fn start_png(&mut self, frame: Arc<colour_worker::Frame>, path: std::path::PathBuf) {
        let worker = std::thread::Builder::new()
            .name("save-png".into())
            .spawn(move || {
                if let Some(folder) = path.parent() {
                    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
                }
                frame.save_png(&path).map_err(|e| e.to_string())?;
                Ok(path)
            });
        match worker {
            Ok(handle) => {
                self.png_worker = Some(handle);
                self.png_status = "Saving PNG…".into();
            }
            Err(error) => self.png_status = format!("Couldn't save PNG. {error}"),
        }
    }

    fn receive_png(&mut self, context: &egui::Context) {
        if let Some(worker) = &self.png_worker {
            if !worker.is_finished() {
                context.request_repaint_after(Duration::from_millis(50));
                return;
            }
            let result = self.png_worker.take().unwrap().join();
            self.png_status = match result {
                Ok(Ok(path)) => format!("PNG saved to {}", path.display()),
                Ok(Err(error)) => format!("Couldn't save PNG. {error}"),
                Err(_) => "Couldn't save PNG. The image worker stopped.".into(),
            };
        }
    }

    fn save_user_preset(&mut self) {
        if self.coordinate_dirty && !self.apply_coordinate_inputs() {
            return;
        }
        if self.preset_load_failed || !self.formula.can_render() {
            return;
        }
        let name = self.preset_name.trim();
        if name.is_empty() || name.len() > 80 {
            self.preset_error = Some("Choose a name of 1–80 characters.".into());
            return;
        }
        if self
            .user_presets
            .iter()
            .any(|preset| preset.name.eq_ignore_ascii_case(name))
        {
            self.preset_error =
                Some("That name already exists. Choose another or delete the old preset.".into());
            return;
        }
        let tracks = self.timeline.tracks.active(self.formula.parameters());
        let timeline = (!tracks.is_empty()).then_some(SavedTimeline {
            fps: self.video_options.fps,
            seconds: self.video_options.seconds,
            tracks,
        });
        let preset = UserPreset {
            name: name.to_owned(),
            real: self.view.re.storage_decimal(),
            imaginary: self.view.im.storage_decimal(),
            zoom: self.view.zoom,
            iterations: self.iterations,
            samples: self.samples,
            quality: self.quality,
            colours: self.colours.clone(),
            animation_speed: self.animation_speed,
            formula: self.formula.saved(),
            timeline,
        };
        let Some(path) = &self.preset_store else {
            return;
        };
        match presets::change(path, presets::Change::Add(&preset)) {
            Ok(updated) => {
                self.user_presets = updated;
                self.selected_preset = Some(self.user_presets.len() - 1);
                self.preset_error = None;
                self.preset_name.clear();
            }
            Err(error) => self.preset_error = Some(format!("Could not save preset: {error}")),
        }
    }

    fn load_user_preset(&mut self, index: usize) {
        if let Some(preset) = self.user_presets.get(index).cloned() {
            match preset.view() {
                Ok(view) => {
                    if !self.confirm_change() {
                        return;
                    }
                    self.timeline.pause();
                    self.view = view;
                    self.formula.load(preset.formula);
                    self.timeline = TimelineEditor::default();
                    if let Some(timeline) = preset.timeline {
                        self.video_options.fps = timeline.fps;
                        self.video_options.seconds = timeline.seconds;
                        self.timeline.tracks = timeline.tracks;
                        self.timeline.open = true;
                    }
                    self.iterations = preset.iterations;
                    self.samples = preset.samples;
                    self.quality = preset.quality;
                    self.colours = preset.colours;
                    self.colour_motion = 0.0;
                    self.animation_speed = preset.animation_speed;
                    self.selected_colour_stop = 0;
                    self.reset_pan_sliders();
                    self.sync_coordinates();
                    self.needs_render = true;
                    self.needs_colour = true;
                    self.preset_error = None;
                }
                Err(error) => self.preset_error = Some(error),
            }
        }
    }

    fn delete_user_preset(&mut self, index: usize) {
        if self.preset_load_failed || index >= self.user_presets.len() {
            return;
        }
        let preset = &self.user_presets[index];
        let Some(path) = &self.preset_store else {
            return;
        };
        match presets::change(path, presets::Change::Delete(preset)) {
            Ok(updated) => {
                self.user_presets = updated;
                self.selected_preset = None;
                self.preset_error = None;
            }
            Err(error) => self.preset_error = Some(format!("Could not remove preset: {error}")),
        }
    }

    fn video_timing(&self) -> Timing {
        Timing {
            fps: self.video_options.fps,
            seconds: self.video_options.seconds,
        }
    }

    fn project_snapshot(&self) -> Project {
        let view = UserPreset {
            name: "Project view".into(),
            real: self.view.re.storage_decimal(),
            imaginary: self.view.im.storage_decimal(),
            zoom: self.view.zoom,
            iterations: self.iterations,
            samples: self.samples,
            quality: self.quality,
            colours: self.colours.clone(),
            animation_speed: self.animation_speed,
            formula: None,
            timeline: None,
        };
        let mut project = Project::new(view, self.formula.draft(), self.video_options.clone());
        if self.video_follow_live {
            project.video.iterations = self.iterations;
            project.video.samples = self.samples;
        }
        project.coordinate_draft = self
            .coordinate_dirty
            .then(|| [self.coordinate_re.clone(), self.coordinate_im.clone()]);
        project.custom_formula = self.formula.enabled;
        project.tracks = self.timeline.tracks.clone();
        project.playhead = self.timeline.position;
        project.timeline_open = self.timeline.open;
        project.timeline_preview = self.timeline.preview;
        project.backend = self.backend;
        project.animate_colours = self.animate;
        project.camera_start = self.video_start.as_ref().map(SavedView::from);
        project.camera_end = self.video_end.as_ref().map(SavedView::from);
        project.video_follow_live = self.video_follow_live;
        project
    }

    fn apply_project(&mut self, project: Project) -> Result<(), String> {
        let view = project.scene.view()?;
        let start = project
            .camera_start
            .map(|camera| camera.view())
            .transpose()?;
        let end = project.camera_end.map(|camera| camera.view()).transpose()?;
        self.view = view;
        self.iterations = project.scene.iterations;
        self.samples = project.scene.samples;
        self.quality = project.scene.quality;
        self.colours = project.scene.colours;
        self.selected_colour_stop = 0;
        self.animate = project.animate_colours;
        self.animation_speed = project.scene.animation_speed;
        self.colour_motion = 0.0;
        self.last_animation = Instant::now();
        self.backend = project.backend;
        self.formula
            .restore(project.formula_draft, project.custom_formula);
        self.timeline = TimelineEditor::default();
        self.timeline.open = project.timeline_open || project.timeline_preview;
        self.timeline.preview = project.timeline_preview;
        self.timeline.tracks = project.tracks;
        self.timeline.position = project.playhead;
        let executable = self.video_options.ffmpeg.clone();
        self.video_options = project.video;
        self.video_options.ffmpeg = executable;
        self.video_follow_live = project.video_follow_live;
        self.video_start = start;
        self.video_end = end;
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.rendering = false;
        self.needs_render = true;
        self.needs_colour = true;
        self.reset_pan_sliders();
        self.sync_coordinates();
        if let Some([real, imaginary]) = project.coordinate_draft {
            self.coordinate_re = real;
            self.coordinate_im = imaginary;
            self.coordinate_dirty = true;
        }
        Ok(())
    }

    fn confirm_change(&mut self) -> bool {
        if !self.coordinate_dirty && !self.project_files.is_dirty(&self.project_snapshot()) {
            return true;
        }
        #[cfg(not(test))]
        use rfd::MessageButtons;
        use rfd::MessageDialogResult;
        #[cfg(test)]
        let choice = self
            .change_response
            .take()
            .expect("unexpected unsaved changes prompt");
        #[cfg(not(test))]
        let choice = rfd::MessageDialog::new()
            .set_title("Mandelbrot Studio")
            .set_description("Save your changes before leaving this project?")
            .set_buttons(MessageButtons::YesNoCancelCustom(
                "Save".into(),
                "Discard".into(),
                "Cancel".into(),
            ))
            .show();
        match choice {
            MessageDialogResult::Yes => self.save_project(false),
            MessageDialogResult::No => true,
            MessageDialogResult::Custom(label) if label == "Save" => self.save_project(false),
            MessageDialogResult::Custom(label) => label == "Discard",
            _ => false,
        }
    }

    fn open_project(&mut self, path: std::path::PathBuf, recovery: bool) {
        // Saving can replace the exact file we are about to open.
        if !self.confirm_change() {
            return;
        }
        let recovery = recovery || crate::project::is_checkpoint(&path);
        let (project, version) = match Project::read_version(&path) {
            Ok(project) => project,
            Err(error) => {
                self.project_files.status = format!("Could not open project: {error}");
                return;
            }
        };
        if let Err(error) = self.apply_project(project) {
            self.project_files.status = error;
            return;
        }
        self.history = editing::History::default();
        self.history.skip = true;
        self.project_files.begin(
            (!recovery).then(|| (path.clone(), version)),
            &self.project_snapshot(),
            recovery,
        );
        self.project_files.status = if recovery {
            "Recovered. Use Save As to name this project.".into()
        } else {
            format!("Opened {}", path.display())
        };
    }

    fn save_project(&mut self, save_as: bool) -> bool {
        if self.coordinate_dirty && !self.apply_coordinate_inputs() {
            self.project_files.status = "Fix the coordinate entry before saving.".into();
            return false;
        }
        let destination = if save_as || self.project_files.path.is_none() {
            rfd::FileDialog::new()
                .add_filter("Mandelbrot Studio project", &["mandelbrot"])
                .set_file_name("fractal.mandelbrot")
                .save_file()
        } else {
            self.project_files.path.clone()
        };
        let Some(mut path) = destination else {
            return false;
        };
        if path.extension().is_none() {
            path.set_extension("mandelbrot");
        }
        let snapshot = self.project_snapshot();
        match self.project_files.save(path.clone(), &snapshot) {
            Ok(()) => {
                self.project_files.status = format!("Saved {}", path.display());
                true
            }
            Err(error) => {
                self.project_files.status = format!("Could not save project: {error}");
                false
            }
        }
    }

    fn project_controls(&mut self, ui: &mut egui::Ui) {
        if ui.button("Open project…").clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Mandelbrot Studio project", &["mandelbrot"])
                .pick_file()
        {
            self.open_project(path, false);
        }
        if ui.button("Save As…").clicked() {
            self.save_project(true);
        }
        if ui.button("Recover autosave…").clicked()
            && let Some(root) = crate::project::recovery_path()
        {
            let directory = root.with_file_name("Recovery");
            if let Some(path) = rfd::FileDialog::new()
                .set_directory(directory)
                .add_filter("Autosaves", &["mandelbrot"])
                .pick_file()
            {
                self.open_project(path, true);
            }
        }
        if let Some(path) = crate::project::recovery_path()
            && path.is_file()
            && ui.button("Recover previous version’s autosave").clicked()
        {
            self.open_project(path, true);
        }
        egui::CollapsingHeader::new("My saved presets").show(ui, |ui| self.preset_controls(ui));
    }

    fn video_request(&self, formula: Option<Formula>) -> VideoRequest {
        let zoom_limit = self.zoom_limit();
        let start = self
            .video_start
            .clone()
            .unwrap_or_else(|| self.view.clone());
        let end = self.video_end.clone().unwrap_or_else(|| {
            let mut view = start.clone();
            view.zoom = (view.zoom + self.video_options.zoom_change).clamp(0.0, zoom_limit);
            view
        });
        let mut options = self.video_options.clone();
        if self.video_follow_live {
            options.iterations = self.iterations;
            options.samples = self.samples;
        }
        VideoRequest {
            options,
            backend: self.backend,
            start,
            end,
            colours: self.colours.clone(),
            formula,
            tracks: self.timeline.tracks.active(self.formula.parameters()),
        }
    }

    fn start_video(&mut self, context: &egui::Context, job: VideoJob) {
        if self.active_video.is_some() {
            return;
        }
        let Ok(formula) = self.formula.active() else {
            self.video_status = "Fix the formula before exporting.".into();
            return;
        };
        if self.coordinate_dirty && !self.apply_coordinate_inputs() {
            self.video_status = "Fix the precise coordinates before exporting.".into();
            return;
        };
        let mut request = self.video_request(formula);
        if job == VideoJob::Draft
            && let Err(error) = request.make_draft()
        {
            self.video_status = error;
            return;
        }
        let snapshot = (job == VideoJob::Export && request.options.checkpoints).then(|| {
            let mut snapshot = self.project_snapshot();
            snapshot.video = request.options.clone();
            snapshot.camera_start = Some(SavedView::from(&request.start));
            snapshot.camera_end = Some(SavedView::from(&request.end));
            snapshot.video_follow_live = false;
            snapshot
        });
        self.run_video(context, job, request, snapshot, job != VideoJob::Estimate);
    }

    fn resume_original(&mut self, ctx: &egui::Context) {
        let mut picker = rfd::FileDialog::new().add_filter("Checkpoint project", &["mandelbrot"]);
        let folder =
            std::path::PathBuf::from(format!("{}.frames", self.video_options.output.trim()));
        if folder.is_dir() {
            picker = picker.set_directory(folder);
        }
        let Some(path) = picker
            .set_title("Choose resume.mandelbrot in the MP4 frames folder")
            .pick_file()
        else {
            return;
        };
        let prepare = || -> Result<_, String> {
            let mut snapshot = Project::read(&path)?;
            let output = path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .and_then(|s| s.strip_suffix(".frames"))
                .ok_or("Select a project inside an MP4 frames folder.")?;
            if !snapshot.video.checkpoints || !path.with_file_name("settings.json").is_file() {
                return Err("Select the resume project saved beside the frames.".into());
            }
            snapshot.video.output = path
                .parent()
                .unwrap()
                .with_file_name(output)
                .to_string_lossy()
                .into_owned();
            snapshot.video.ffmpeg.clone_from(&self.video_options.ffmpeg);
            let request = snapshot.checkpoint_request()?;
            Ok((request, snapshot))
        };
        match prepare() {
            Ok((request, snapshot)) => {
                self.run_video(ctx, VideoJob::Export, request, Some(snapshot), true)
            }
            Err(error) => self.video_status = error,
        }
    }

    fn run_video(
        &mut self,
        context: &egui::Context,
        job: VideoJob,
        request: VideoRequest,
        snapshot: Option<Project>,
        checking: bool,
    ) {
        let resumable = !checking && snapshot.is_some();
        let control = Arc::new(VideoControl::new());
        let worker_control = Arc::clone(&control);
        let context = context.clone();
        let (sender, receiver) = mpsc::channel();
        match std::thread::Builder::new()
            .name("mandelbrot-video".into())
            .spawn(move || {
                if checking {
                    let report = video::Preflight::check(&request, &worker_control);
                    let result = report.map(|report| {
                        Box::new(output::CheckedJob {
                            job,
                            request,
                            snapshot,
                            report,
                            accept_size: false,
                        })
                    });
                    let _ = sender.send(VideoEvent::Checked(result));
                } else if job == VideoJob::Estimate {
                    let _ = sender.send(VideoEvent::Estimate(video::estimate(
                        &request,
                        &worker_control,
                    )));
                } else {
                    let result =
                        video::export(&request, snapshot.as_ref(), worker_control, |progress| {
                            let _ = sender.send(VideoEvent::Progress(progress));
                            context.request_repaint();
                        });
                    let _ = sender.send(VideoEvent::Finished(result));
                }
                context.request_repaint();
            }) {
            Ok(worker) => {
                self.video_progress = 0.0;
                self.video_status = if checking {
                    "Checking destination, checkpoints and encoder…"
                } else if job == VideoJob::Estimate {
                    "Measuring sample frames…"
                } else {
                    "Starting video export…"
                }
                .into();
                self.active_video = Some(ActiveVideo {
                    worker,
                    control,
                    receiver,
                    resumable,
                    job,
                });
            }
            Err(error) => self.video_status = format!("Could not start video worker: {error}"),
        }
    }

    fn receive_video(&mut self) {
        let mut finished = false;
        if let Some(active) = &self.active_video {
            loop {
                let event = match active.receiver.try_recv() {
                    Ok(event) => event,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.video_status = "The video worker stopped unexpectedly.".into();
                        finished = true;
                        break;
                    }
                };
                match event {
                    VideoEvent::Progress(progress) => {
                        let done = progress.completed;
                        let total = progress.total;
                        self.video_progress = done as f32 / total as f32;
                        self.video_status = if done == total {
                            format!(
                                "Encoding and saving… · {} saved frames reused",
                                progress.reused
                            )
                        } else {
                            let backend = if progress.renderer.is_empty() {
                                "Saved frames"
                            } else {
                                &progress.renderer
                            };
                            format!(
                                "Frame {done} / {total} · {backend} · {} reused · about {} left",
                                progress.reused,
                                video::format_duration(progress.remaining)
                            )
                        };
                    }
                    VideoEvent::Finished(result) => {
                        self.video_status = match result {
                            Ok(path) => format!("Saved video: {}", path.display()),
                            Err(error) if active.control.checkpoint_ready.load(Ordering::Acquire) && error == "Export cancelled." => {
                                "Export paused. Use Resume original export and select resume.mandelbrot in the frames folder.".into()
                            }
                            Err(error) => error,
                        };
                        finished = true;
                        break;
                    }
                    VideoEvent::Checked(result) => {
                        match result {
                            Ok(ready) if !active.control.is_cancelled() => {
                                self.checked = Some(ready);
                                self.video_status.clear();
                            }
                            Ok(_) => self.video_status = "Check cancelled.".into(),
                            Err(error) => self.video_status = error,
                        }
                        finished = true;
                        break;
                    }
                    VideoEvent::Estimate(result) => {
                        self.video_status = result.unwrap_or_else(|error| error);
                        finished = true;
                        break;
                    }
                }
            }
        }
        if finished && let Some(active) = self.active_video.take() {
            let _ = active.worker.join();
        }
    }

    fn preview_video_settings(&self) -> (Timing, [u32; 2], f64, bool, u32, usize) {
        let options = &self.video_options;
        let detail = if self.video_follow_live {
            (self.iterations, self.samples)
        } else {
            (options.iterations, options.samples)
        };
        (
            self.video_timing(),
            [options.width, options.height],
            options.zoom_change,
            options.smooth_camera,
            detail.0,
            detail.1,
        )
    }

    fn video_controls(&mut self, ui: &mut egui::Ui) {
        let previous_settings = self.preview_video_settings();
        let previous_colour_speed = self.video_options.colour_speed;
        let mut camera_changed = false;
        ui.label(
            RichText::new("Animate a view or a captured camera path, then encode it as MP4.")
                .size(11.0)
                .color(TEXT_DIM),
        );
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!self.timeline.preview, egui::Button::new("Capture start"))
                .on_disabled_hover_text("Return to the live view to capture a camera position.")
                .clicked()
                && (!self.coordinate_dirty || self.apply_coordinate_inputs())
            {
                self.video_start = Some(self.view.clone());
                camera_changed = true;
            }
            if ui
                .add_enabled(!self.timeline.preview, egui::Button::new("Capture end"))
                .on_disabled_hover_text("Return to the live view to capture a camera position.")
                .clicked()
                && (!self.coordinate_dirty || self.apply_coordinate_inputs())
            {
                self.video_end = Some(self.view.clone());
                camera_changed = true;
            }
        });
        let start = self
            .video_start
            .as_ref()
            .map_or("current view".to_owned(), |v| format!("10^{:.2}", v.zoom));
        let end = self
            .video_end
            .as_ref()
            .map_or("zoom slider".to_owned(), |v| format!("10^{:.2}", v.zoom));
        ui.label(
            RichText::new(format!("Start: {start}  ·  End: {end}"))
                .size(11.0)
                .color(TEXT_DIM),
        );
        ui.horizontal(|ui| {
            if ui.button("Clear start").clicked() {
                camera_changed |= self.video_start.take().is_some();
            }
            if ui.button("Clear end").clicked() {
                camera_changed |= self.video_end.take().is_some();
            }
        });
        ui.label("Zoom change (log10)");
        ui.add_enabled(
            self.video_end.is_none(),
            egui::Slider::new(&mut self.video_options.zoom_change, -200.0..=200.0),
        )
        .on_hover_text(
            "When no end view is captured, this changes the log10 zoom from the starting view.",
        );
        ui.checkbox(
            &mut self.video_options.smooth_camera,
            "Ease camera movement",
        );
        ui.label("Colour speed (cycles / second)");
        ui.add(egui::Slider::new(&mut self.video_options.colour_speed, -0.5..=0.5).step_by(0.005))
            .on_hover_text("Palette cycles per second; negative values reverse the direction.");
        if ui.button("Open animation timeline").clicked() {
            self.timeline.open = true;
        }
        ui.add_space(6.0);
        ui.label("Duration (seconds)");
        ui.add(egui::Slider::new(
            &mut self.video_options.seconds,
            1..=MAX_SECONDS,
        ));
        ui.label("Frames per second");
        ui.add(egui::Slider::new(&mut self.video_options.fps, 1..=MAX_FPS));
        ui.label("Width (pixels)");
        ui.add(egui::Slider::new(&mut self.video_options.width, 64..=3840).step_by(2.0));
        ui.label("Height (pixels)");
        ui.add(egui::Slider::new(&mut self.video_options.height, 64..=2160).step_by(2.0));
        ui.checkbox(
            &mut self.video_follow_live,
            "Match live iterations and antialiasing",
        );
        if self.video_follow_live {
            self.video_options.iterations = self.iterations;
            self.video_options.samples = self.samples;
        }
        ui.label("Iterations");
        ui.add_enabled(
            !self.video_follow_live,
            egui::Slider::new(&mut self.video_options.iterations, 32..=500_000).logarithmic(true),
        );
        ui.label("Antialiasing samples per axis");
        ui.add_enabled(
            !self.video_follow_live,
            egui::Slider::new(&mut self.video_options.samples, 1..=8),
        );
        let sample_bytes = self.video_options.width as u64
            * self.video_options.height as u64
            * self.video_options.samples as u64
            * self.video_options.samples as u64
            * 4;
        let colour = if sample_bytes > video::MAX_SAMPLE_BYTES {
            Color32::LIGHT_RED
        } else {
            TEXT_DIM
        };
        ui.label(
            RichText::new(format!(
                "Sample memory: ~{} MiB / 1536 MiB",
                sample_bytes / (1024 * 1024)
            ))
            .size(11.0)
            .color(colour),
        );
        if ui.button("Copy live detail settings").clicked() {
            self.video_options.iterations = self.iterations;
            self.video_options.samples = self.samples;
            self.video_options.colour_speed = self.animation_speed;
        }
        ui.add_space(6.0);
        egui::ComboBox::from_id_salt("video_encoder")
            .selected_text(self.video_options.encoder.name())
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut self.video_options.encoder,
                    Encoder::Software,
                    Encoder::Software.name(),
                );
                ui.selectable_value(
                    &mut self.video_options.encoder,
                    Encoder::Nvidia,
                    Encoder::Nvidia.name(),
                );
            });
        ui.label("Quality: lower is better (NVIDIA 0 = auto)");
        ui.add(egui::Slider::new(&mut self.video_options.quality, 0..=51));
        ui.label("Encoder detail");
        ui.add(egui::Slider::new(
            &mut self.video_options.encoding_speed,
            1..=5,
        ))
        .on_hover_text("Higher settings generally compress better but take longer.");
        ui.label(
            RichText::new("FFmpeg executable")
                .size(11.0)
                .color(TEXT_DIM),
        );
        ui.text_edit_singleline(&mut self.video_options.ffmpeg);
        ui.label(RichText::new("Output MP4 path").size(11.0).color(TEXT_DIM));
        ui.add(
            egui::TextEdit::singleline(&mut self.video_options.output).desired_width(f32::INFINITY),
        );
        if ui.button("Generate a new output name").clicked() {
            let parent = std::path::Path::new(&self.video_options.output)
                .parent()
                .map(std::path::Path::to_path_buf);
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            self.video_options.output = parent
                .unwrap_or_else(|| std::path::PathBuf::from("."))
                .join(format!("mandelbrot-{stamp}.mp4"))
                .to_string_lossy()
                .into_owned();
        }
        ui.label(
            RichText::new(format!(
                "{} frames · existing files are protected",
                self.video_options.fps * self.video_options.seconds
            ))
            .size(11.0)
            .color(TEXT_DIM),
        );
        self.processor_controls(ui);
        ui.checkbox(&mut self.video_options.checkpoints, "Save frame checkpoints")
            .on_hover_text("Keep rendered PNG frames beside the MP4 so you can pause and resume. Long clips can use substantial disk space.");
        self.inspection_buttons(ui);
        if self.active_video.is_none() && self.checked.is_none() {
            if ui.button("Resume original export…").on_hover_text("Choose resume.mandelbrot in the saved .mp4.frames folder. The current edit stays open.").clicked(){
                self.resume_original(ui.ctx());
            }
            if ui
                .add_enabled(
                    self.formula.can_render(),
                    egui::Button::new(if self.video_options.checkpoints {
                        "Export / resume MP4"
                    } else {
                        "Export video with FFmpeg"
                    }),
                )
                .on_disabled_hover_text("Fix the formula before exporting.")
                .clicked()
            {
                self.start_video(ui.ctx(), VideoJob::Export);
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(self.formula.can_render(), egui::Button::new("Draft MP4"))
                    .on_hover_text(
                        "Export the whole clip using fewer pixels, up to 15 FPS, and one sample per pixel.",
                    )
                    .clicked()
                {
                    self.start_video(ui.ctx(), VideoJob::Draft);
                }
                if ui
                    .add_enabled(
                        self.formula.can_render(),
                        egui::Button::new("Estimate time"),
                    )
                    .on_hover_text("Time sample frames using the selected render settings.")
                    .clicked()
                {
                    self.start_video(ui.ctx(), VideoJob::Estimate);
                }
            });
        } else {
            if let Some(active) = &self.active_video {
                if active.job != VideoJob::Estimate {
                    ui.add(egui::ProgressBar::new(self.video_progress).show_percentage());
                }
                let label = if active.resumable {
                    "Pause export"
                } else {
                    "Cancel"
                };
                if ui.button(label).clicked() {
                    active.control.cancel();
                    self.video_status = "Stopping…".into();
                }
            }
        }
        if self.timeline.preview {
            self.needs_render |=
                camera_changed || previous_settings != self.preview_video_settings();
            self.needs_colour |= previous_colour_speed != self.video_options.colour_speed;
        }
        if previous_settings.0 != self.video_timing() {
            self.timeline.retime(self.video_timing());
        }
    }

    fn processor_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Fractal processor").on_hover_text(
                "Runs the fractal calculation for the canvas and export. Deep views and some settings use the CPU for precision.",
            );
            for backend in [Backend::Cpu, Backend::Gpu] {
                if ui.selectable_value(&mut self.backend, backend, backend.label()).changed() {
                    self.needs_render = true;
                }
            }
        });
    }

    fn preset_controls(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("Save your view, formula, colours and keyframes locally.")
                .size(11.0)
                .color(TEXT_DIM),
        );
        ui.add(
            egui::TextEdit::singleline(&mut self.preset_name)
                .hint_text("Name your preset")
                .desired_width(f32::INFINITY),
        );
        if ui
            .add_enabled(
                !self.preset_load_failed && self.formula.can_render(),
                egui::Button::new("Save current preset"),
            )
            .clicked()
        {
            self.save_user_preset();
        }
        if !self.user_presets.is_empty() {
            let selected = self
                .selected_preset
                .and_then(|i| self.user_presets.get(i))
                .map_or("Choose a saved preset", |p| p.name.as_str());
            egui::ComboBox::from_id_salt("user_presets")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for (index, preset) in self.user_presets.iter().enumerate() {
                        ui.selectable_value(&mut self.selected_preset, Some(index), &preset.name);
                    }
                });
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(self.selected_preset.is_some(), egui::Button::new("Load"))
                    .clicked()
                    && let Some(index) = self.selected_preset
                {
                    self.load_user_preset(index);
                }
                if ui
                    .add_enabled(
                        self.selected_preset.is_some() && !self.preset_load_failed,
                        egui::Button::new("Delete"),
                    )
                    .clicked()
                    && let Some(index) = self.selected_preset
                {
                    self.delete_user_preset(index);
                }
            });
        }
        if let Some(error) = &self.preset_error {
            ui.colored_label(Color32::LIGHT_RED, error);
        }
    }

    fn colour_controls(&mut self, ui: &mut egui::Ui) {
        egui::ComboBox::from_id_salt("palette")
            .selected_text(self.colours.palette.name())
            .width(ui.available_width() - 8.0)
            .show_ui(ui, |ui| {
                for palette in Palette::ALL {
                    if ui
                        .selectable_value(&mut self.colours.palette, palette, palette.name())
                        .changed()
                    {
                        self.needs_colour = true;
                    }
                }
            });
        let stops = if self.colours.palette == Palette::Custom {
            self.colours.custom.as_slice()
        } else {
            self.colours.palette.preset_stops()
        };
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width() - 2., 18.), Sense::hover());
        for i in 0..128 {
            let t = i as f32 / 128. * (stops.len() - 1) as f32;
            let idx = t as usize;
            let colour = |n: usize| Color32::from_rgb(stops[n][0], stops[n][1], stops[n][2]);
            let mut stripe = rect;
            stripe.min.x += rect.width() * i as f32 / 128.;
            stripe.max.x = stripe.min.x + rect.width() / 128. + 0.5;
            ui.painter().rect_filled(
                stripe,
                0.,
                colour(idx).lerp_to_gamma(colour(idx + 1), t.fract()),
            );
        }
        if ui.button("Create palette from current").clicked() {
            if self.colours.palette != Palette::Custom {
                self.colours.custom = self.colours.palette.preset_stops().to_vec();
            }
            self.colours.palette = Palette::Custom;
            self.selected_colour_stop = 0;
            self.needs_colour = true;
        }
        if self.colours.palette == Palette::Custom {
            self.selected_colour_stop =
                self.selected_colour_stop.min(self.colours.custom.len() - 1);
            ui.label("Colour stop");
            ui.add(egui::Slider::new(
                &mut self.selected_colour_stop,
                0..=self.colours.custom.len() - 1,
            ));
            let colour = &mut self.colours.custom[self.selected_colour_stop];
            if ui.color_edit_button_srgb(colour).changed() {
                self.needs_colour = true;
            }
            for (index, label) in ["Red", "Green", "Blue"].into_iter().enumerate() {
                ui.label(label);
                if ui
                    .add(egui::Slider::new(&mut colour[index], 0..=255))
                    .changed()
                {
                    self.needs_colour = true;
                }
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(self.colours.custom.len() < 8, egui::Button::new("Add stop"))
                    .clicked()
                {
                    let value = self.colours.custom[self.selected_colour_stop];
                    self.selected_colour_stop += 1;
                    self.colours.custom.insert(self.selected_colour_stop, value);
                    self.needs_colour = true;
                }
                if ui
                    .add_enabled(
                        self.colours.custom.len() > 2,
                        egui::Button::new("Remove stop"),
                    )
                    .clicked()
                {
                    self.colours.custom.remove(self.selected_colour_stop);
                    self.selected_colour_stop =
                        self.selected_colour_stop.min(self.colours.custom.len() - 1);
                    self.needs_colour = true;
                }
            });
        }
        ui.label("Shift");
        if ui
            .add(egui::Slider::new(&mut self.colours.phase, 0.0..=1.0))
            .changed()
        {
            self.colour_motion = 0.0;
            self.needs_colour = true;
        }
        ui.label("Bands");
        if ui
            .add(egui::Slider::new(&mut self.colours.density, 0.1..=4.0))
            .changed()
        {
            self.needs_colour = true;
        }
        ui.label("Brightness");
        if ui
            .add(egui::Slider::new(&mut self.colours.brightness, 0.0..=2.0))
            .changed()
        {
            self.needs_colour = true;
        }
        ui.horizontal(|ui| {
            ui.label("Interior colour");
            if ui
                .color_edit_button_srgb(&mut self.colours.interior)
                .changed()
            {
                self.needs_colour = true;
            }
        });
        if ui.checkbox(&mut self.animate, "Animate colours").changed() {
            self.last_animation = Instant::now();
            if !self.animate {
                self.freeze_phase();
            }
        }
        ui.label("Speed");
        if ui
            .add(egui::Slider::new(&mut self.animation_speed, 0.0..=0.5).step_by(0.005))
            .changed()
        {
            self.last_animation = Instant::now();
            if self.animation_speed == 0.0 {
                self.freeze_phase();
            }
        }
    }

    fn freeze_phase(&mut self) {
        self.colours.phase = (self.colours.phase + self.colour_motion).rem_euclid(1.0);
        self.colour_motion = 0.0;
        self.needs_colour = true;
    }

    fn coordinate_row(&mut self, ui: &mut egui::Ui, real: bool) -> egui::Response {
        ui.label(
            RichText::new(if real { "Real" } else { "Imaginary" })
                .size(11.0)
                .color(TEXT_DIM),
        );
        ui.horizontal(|ui| {
            let handle = ui
                .add(
                    egui::Button::new("")
                        .min_size(Vec2::new(32., 24.))
                        .sense(Sense::drag()),
                )
                .on_hover_text("Drag left or right to adjust this coordinate at the current zoom.");
            let centre = handle.rect.center();
            let stroke = egui::Stroke::new(1.5, self.appearance.theme.accent());
            for direction in [-1., 1.] {
                let tip = centre + egui::vec2(8. * direction, 0.);
                ui.painter().line_segment([centre, tip], stroke);
                for dy in [-4., 4.] {
                    ui.painter()
                        .line_segment([tip, tip + egui::vec2(-4. * direction, dy)], stroke);
                }
            }
            if handle.dragged() {
                let delta = ui.ctx().input(|input| input.pointer.delta().x) as f64;
                self.drag_coordinate(real, delta);
            }
            let text = if real {
                &mut self.coordinate_re
            } else {
                &mut self.coordinate_im
            };
            if ui
                .add(
                    egui::TextEdit::singleline(text)
                        .char_limit(450)
                        .desired_width(ui.available_width()),
                )
                .changed()
            {
                self.coordinate_dirty = true;
                self.coordinate_error = None;
            }
            handle
        })
        .inner
    }

    fn coordinate_controls(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("Drag either arrow or type exact coordinates.")
                .size(11.0)
                .color(TEXT_DIM),
        );
        let _ = self.coordinate_row(ui, true);
        let _ = self.coordinate_row(ui, false);
        ui.label("Drag sensitivity");
        ui.add(
            egui::Slider::new(&mut self.coordinate_drag_sensitivity, 0.00001..=0.05)
                .logarithmic(true),
        );
        ui.horizontal(|ui| {
            if ui.button("Apply").clicked() {
                self.apply_coordinate_inputs();
            }
            if ui.button("Use current").clicked() {
                self.sync_coordinates();
            }
        });
        if self.coordinate_dirty {
            ui.label(
                RichText::new("Unapplied edits")
                    .size(11.0)
                    .color(self.appearance.theme.accent()),
            );
        }
        if let Some(error) = &self.coordinate_error {
            ui.colored_label(Color32::LIGHT_RED, error);
        }
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let compact = self.appearance.theme == Theme::TidalBloom;
        if compact {
            ui.horizontal(|ui| {
                for (i, label) in ["Explore", "Formula", "Colour"].iter().enumerate() {
                    ui.selectable_value(&mut self.sidebar_tab, i, *label);
                }
            });
            ui.separator();
            if self.sidebar_tab == 2 {
                self.inspector(ui);
                return;
            }
        }
        if !compact || self.sidebar_tab == 1 {
            section(ui, "Formula");
            self.formula_controls(ui);
            self.gallery_button(ui);
            ui.separator();
        }
        if !compact || self.sidebar_tab == 0 {
            if compact {
                section(ui, "Precise coordinates");
                self.coordinate_controls(ui);
                ui.separator();
                self.processor_controls(ui);
            }
            section(ui, "Explore");
            self.explore(ui);
        }
        if compact && self.sidebar_tab == 0 {
            self.gallery_button(ui);
        }
    }

    fn gallery_button(&mut self, ui: &mut egui::Ui) {
        let gallery = ui.add_sized([ui.available_width(),32.],egui::Button::new(RichText::new("Variation gallery").color(self.appearance.theme.accent()))).on_hover_text(
            "Explore seeded variations of the active custom formula. The built-in view starts from Julia."
        );
        if gallery.clicked() && !self.gallery.reopen() {
            match self.gallery_scene() {
                Ok(scene) => self.gallery.start(ui.ctx(), scene, self.backend),
                Err(error) => {
                    self.gallery.open = true;
                    self.gallery.status = error;
                }
            }
        }
    }

    fn explore(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().slider_width = ui.available_width() - 4.;
        let zoom_limit = self.zoom_limit();
        ui.horizontal(|ui| {
            ui.label("Zoom");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::DragValue::new(&mut self.view.zoom)
                            .range(0.0..=zoom_limit)
                            .speed(0.02)
                            .max_decimals(2)
                            .prefix("10^"),
                    )
                    .changed()
                {
                    self.reset_pan_sliders();
                    self.needs_render = true;
                }
            });
        });
        let range = ((self.view.zoom + 10.0).max(20.0) / 10.0)
            .ceil()
            .mul_add(10.0, 0.0)
            .min(zoom_limit);
        let limit = self.zoom_drag_range.unwrap_or(range).min(zoom_limit);
        let response =
            ui.add(egui::Slider::new(&mut self.view.zoom, 0.0..=limit).show_value(false));
        self.zoom_drag_range = response.is_pointer_button_down_on().then_some(limit);
        if response.changed() {
            self.reset_pan_sliders();
            self.needs_render = true;
        }
        ui.add_space(8.0);
        ui.label("Pan left / right");
        let previous_horizontal = self.pan_horizontal;
        let horizontal =
            ui.add(egui::Slider::new(&mut self.pan_horizontal, -1.0..=1.0).show_value(false));
        if horizontal.changed() {
            self.pan_by_slider(self.pan_horizontal - previous_horizontal, 0.0);
        }
        if horizontal.drag_stopped() || horizontal.lost_focus() {
            self.pan_horizontal = 0.0;
        }
        ui.label("Pan down / up");
        let previous_vertical = self.pan_vertical;
        let vertical =
            ui.add(egui::Slider::new(&mut self.pan_vertical, -1.0..=1.0).show_value(false));
        if vertical.changed() {
            self.pan_by_slider(0.0, self.pan_vertical - previous_vertical);
        }
        if vertical.drag_stopped() || vertical.lost_focus() {
            self.pan_vertical = 0.0;
        }
        ui.label(
            RichText::new("Pan sliders reset when released · scroll to zoom at the pointer")
                .size(11.0)
                .color(TEXT_DIM),
        );
        ui.add_space(12.0);
        egui::ComboBox::from_id_salt("locations")
            .selected_text("Jump to a location…")
            .width(ui.available_width() - 8.0)
            .show_ui(ui, |ui| {
                for name in ["Overview", "Seahorse valley", "Elephant valley"] {
                    if ui.selectable_label(false, name).clicked() {
                        self.preset(name);
                    }
                }
                ui.separator();
                for (index, (_, _, size)) in UPSTREAM_LOCATIONS.iter().enumerate() {
                    let name = format!("Original {} · {:.2e}", index + 1, size);
                    if ui.selectable_label(false, name).clicked() {
                        self.select_upstream_preset(index);
                    }
                }
            });
        egui::CollapsingHeader::new("My saved presets").show(ui, |ui| self.preset_controls(ui));
        if self.appearance.theme == Theme::GoldenOrbit {
            egui::CollapsingHeader::new("Precise coordinates")
                .show(ui, |ui| self.coordinate_controls(ui));
        }
    }

    fn inspector(&mut self, ui: &mut egui::Ui) {
        section(ui, "Colour");
        self.colour_controls(ui);
        ui.separator();
        section(ui, "Detail");
        ui.spacing_mut().slider_width = ui.available_width() - 4.;
        self.processor_controls(ui);
        ui.horizontal(|ui| {
            ui.label("Iterations");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(format!("{}", self.iterations)).color(TEXT_DIM));
            });
        });
        if ui
            .add(
                egui::Slider::new(&mut self.iterations, 32..=500_000)
                    .logarithmic(true)
                    .show_value(false),
            )
            .changed()
        {
            self.needs_render = true;
        }
        ui.horizontal(|ui| {
            ui.label("Render size");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(format!("{:.0}%", self.quality * 100.0)).color(TEXT_DIM));
            });
        });
        if ui
            .add(egui::Slider::new(&mut self.quality, 0.25..=1.0).show_value(false))
            .changed()
        {
            self.needs_render = true;
        }
        ui.horizontal(|ui| {
            ui.label("Antialiasing");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if self.samples == 1 {
                    "Off".to_owned()
                } else {
                    format!("{} × {}", self.samples, self.samples)
                };
                ui.label(RichText::new(label).color(TEXT_DIM));
            });
        });
        if ui
            .add(egui::Slider::new(&mut self.samples, 1..=8).show_value(false))
            .changed()
        {
            self.needs_render = true;
        }
        if self.view.zoom >= 9.0 {
            ui.label(
                RichText::new("Deep views can take longer; raise iterations for more detail.")
                    .size(11.0)
                    .color(self.appearance.theme.accent()),
            );
        }
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let available = ui.available_size();
        let sense = if self.timeline.preview {
            Sense::hover()
        } else {
            Sense::click_and_drag()
        };
        let (canvas, response) = ui.allocate_exact_size(available, sense);
        ui.painter()
            .rect_filled(canvas, 0.0, Color32::from_rgb(8, 9, 18));
        let rect = if self.timeline.preview {
            let target = egui::vec2(
                self.video_options.width as f32,
                self.video_options.height as f32,
            );
            let scale = (canvas.width() / target.x).min(canvas.height() / target.y);
            egui::Rect::from_center_size(canvas.center(), target * scale)
        } else {
            canvas
        };
        if let Some(texture) = &self.texture {
            ui.painter().image(
                texture.id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        if response.dragged() {
            let delta = ui.ctx().input(|input| input.pointer.delta());
            let span = self.view.span();
            self.view.translate(
                -(delta.x as f64) / rect.height() as f64 * span,
                delta.y as f64 / rect.height() as f64 * span,
            );
            self.reset_pan_sliders();
            self.needs_render = true;
            self.sync_coordinates_if_clean();
        }
        if response.hovered() && !self.timeline.preview {
            let scroll = ui.ctx().input(|input| input.smooth_scroll_delta.y);
            if scroll.abs() > 0.01
                && let Some(pointer) = ui.ctx().pointer_hover_pos()
            {
                let x = (pointer.x - rect.center().x) as f64 / rect.height() as f64;
                let y = (rect.center().y - pointer.y) as f64 / rect.height() as f64;
                let new_zoom = (self.view.zoom + scroll as f64 * 0.0025).min(self.zoom_limit());
                self.view.zoom_at(new_zoom, x, y);
                self.reset_pan_sliders();
                self.needs_render = true;
                self.sync_coordinates_if_clean();
            }
        }
        let pixels_per_point = ui.ctx().pixels_per_point();
        let width = (rect.width() * pixels_per_point * self.quality).max(1.0);
        let height = (rect.height() * pixels_per_point * self.quality).max(1.0);
        let moving = self.timeline.is_moving();
        let (max_width, max_height) = if moving {
            (256.0, 256.0)
        } else {
            (1600.0, 1200.0)
        };
        let cap = (max_width / width).min(max_height / height).min(1.0);
        let size = (
            (width * cap).round() as usize,
            (height * cap).round() as usize,
        );
        let mode_changed = moving != self.fast_preview
            || self.timeline.preview != self.requested_timeline_time.is_some();
        if (self.needs_render || size != self.render_size || mode_changed)
            && (!moving || !self.rendering || mode_changed)
            && self.formula.can_render()
        {
            self.schedule(size.0, size.1);
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if !ui.ctx().input(|i| i.pointer.any_down()) {
            self.zoom_drag_range = None;
        }
        self.receive();
        self.receive_video();
        let timing = self.video_timing();
        self.needs_render |= self.timeline.advance(&ctx, timing);
        if !self.timeline.preview && self.animate && self.animation_speed > 0.0 {
            let elapsed = self.last_animation.elapsed().as_secs_f32().min(0.1);
            self.colour_motion =
                (self.colour_motion + elapsed * self.animation_speed).rem_euclid(1.0);
            self.last_animation = Instant::now();
            self.needs_colour = true;
            ctx.request_repaint_after(Duration::from_millis(33));
        } else {
            self.last_animation = Instant::now();
        }
        let prior = self.project_snapshot();
        self.history.skip = false;
        self.history_shortcuts(&ctx);
        self.backdrop(ui);
        self.toolbar(ui);
        self.receive_png(&ctx);
        self.messages(ui);
        let full_timeline =
            self.appearance.theme == Theme::GoldenOrbit || ui.available_width() < 1110.;
        if full_timeline {
            self.timeline_panel(ui);
        }
        self.side_panels(ui);
        if !full_timeline {
            self.timeline_panel(ui);
        }
        self.update_texture(&ctx);
        self.artwork(ui);
        if self.video_open {
            let mut open = true;
            egui::Window::new("Video export · MP4")
                .default_width(390.)
                .default_height(620.)
                .open(&mut open)
                .vscroll(true)
                .show(&ctx, |ui| {
                    if !self.video_status.is_empty() {
                        ui.label(&self.video_status);
                    }
                    self.video_controls(ui);
                });
            self.video_open = open;
        }
        if self.appearance_saved != self.appearance && !ctx.input(|i| i.pointer.any_down()) {
            if let Some(retry) = self.appearance_retry.filter(|time| *time > Instant::now()) {
                ctx.request_repaint_after(retry.saturating_duration_since(Instant::now()));
            } else {
                match self.appearance.save() {
                    Ok(()) => {
                        self.appearance_saved = self.appearance;
                        self.appearance_retry = None;
                        if self
                            .project_files
                            .status
                            .starts_with("Appearance settings could not")
                        {
                            self.project_files.status.clear();
                        }
                    }
                    Err(error) => {
                        self.project_files.status =
                            format!("Appearance settings could not be saved. Retrying. {error}");
                        self.appearance_retry = Some(Instant::now() + Duration::from_secs(3));
                        ctx.request_repaint_after(Duration::from_secs(3));
                    }
                }
            }
        }
        if self.gallery.open {
            let live = self.gallery_scene();
            match self.gallery.show(&ctx, self.backend, || live) {
                Some(GalleryAction::Use(choice)) => self.apply_gallery_choice(choice),
                Some(GalleryAction::Save(choice)) => self.save_gallery_choice(choice),
                None => {}
            }
        }
        self.show_mapping(&ctx);
        self.show_check(&ctx);
        self.show_inspector(&ctx);
        let project = self.project_snapshot();
        self.history
            .observe(prior, &project, ctx.input(|i| i.pointer.any_down()));
        if self.project_files.recovery.is_some() {
            self.project_files
                .observe(project, self.timeline.is_moving(), &ctx);
        }
        if self.rendering {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn set_minimized(&mut self, minimized: bool) {
        if minimized && !self.was_minimized {
            self.timeline.pause();
            self.generation.fetch_add(1, Ordering::Relaxed);
            self.rendering = false;
            self.was_minimized = true;
        } else if !minimized && self.was_minimized {
            self.needs_render = true;
            self.was_minimized = false;
            self.last_animation = Instant::now();
        }
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        self.project_files.flush();
        self.gallery.stop();
        if let Some(worker) = self.png_worker.take() {
            let _ = worker.join();
        }
        self.generation.fetch_add(1, Ordering::Relaxed);
        if let Some(active) = self.active_video.take() {
            active.control.cancel();
            let _ = active.worker.join();
        }
    }
}

impl eframe::App for Studio {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let minimized = ctx.input(|input| input.viewport().minimized.unwrap_or(false));
        self.set_minimized(minimized);
        self.receive_video();
        if ctx.input(|i| i.viewport().close_requested()) && !self.confirm_change() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }
}

fn section(ui: &mut egui::Ui, name: &str) {
    ui.add_space(5.);
    ui.label(RichText::new(name).size(20.).strong());
    ui.add_space(4.);
}

#[cfg(test)]
fn configure_style(ctx: &egui::Context) {
    Theme::default().apply(ctx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_and_autosave_restore_an_exact_view_formula_draft_and_video_settings() {
        use crate::timeline::{Interpolation, Position};

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("test.mandelbrot");
        let recovery = folder.path().join("recovery.mandelbrot");
        let context = egui::Context::default();
        let mut studio = Studio::with_context(&context);
        studio.project_files.recovery = Some(recovery.clone());
        studio
            .project_files
            .observe(studio.project_snapshot(), false, &context);
        assert!(!recovery.exists());

        studio.backend = Backend::Gpu;
        let mut formula = JULIA.settings();
        formula.recurrence = "z^2 +".into();
        studio.formula.restore(formula.clone(), true);
        studio.view.re = Fixed::parse("-1e-248").unwrap();
        studio.view.im = deep_preset().im;
        studio.view.zoom = 6.0;
        studio.video_start = Some(studio.view.clone());
        studio.video_end = Some(View {
            zoom: 7.0,
            ..studio.view.clone()
        });
        studio.video_follow_live = false;
        studio.video_options.width = 1920;
        studio.video_options.height = 1080;
        studio.video_options.checkpoints = true;
        studio.video_options.output = folder
            .path()
            .join("test.mp4")
            .to_string_lossy()
            .into_owned();
        studio.video_options.ffmpeg = "locally-configured-ffmpeg".into();
        studio.timeline.open = true;
        studio.timeline.preview = true;
        studio.timeline.position = Position::from_fraction(0.33);
        studio
            .timeline
            .tracks
            .set_key("a", Position::START, -0.4)
            .unwrap();
        studio
            .timeline
            .tracks
            .set_key("a", Position::END, 0.4)
            .unwrap();
        studio.timeline.tracks.set_segment_easing(
            "a",
            Position::START,
            Some(Interpolation::Smooth),
        );

        let snapshot = studio.project_snapshot();
        snapshot.write(&path).unwrap();
        studio.project_files.observe(snapshot, false, &context);
        studio.project_files.flush();
        let mut restored = Studio::with_context(&context);
        restored.project_files.recovery = None;
        restored.video_options.ffmpeg = "this-machines-ffmpeg".into();
        for path in [path, recovery] {
            restored
                .apply_project(Project::read(&path).unwrap())
                .unwrap();
            assert_eq!(restored.view.re, studio.view.re);
            assert_eq!(restored.view.im, studio.view.im);
            assert_eq!(restored.video_end.as_ref().unwrap().re, studio.view.re);
            assert_eq!(restored.video_end.as_ref().unwrap().zoom, 7.0);
            assert_eq!(restored.backend, Backend::Gpu);
            assert_eq!(restored.formula.draft().recurrence, formula.recurrence);
            assert!(!restored.formula.can_render());
            assert!(restored.timeline.preview && restored.timeline.open);
            assert_eq!(restored.timeline.position, studio.timeline.position);
            assert_eq!(restored.timeline.tracks, studio.timeline.tracks);
            assert_eq!(restored.video_options.width, 1920);
            assert!(restored.video_options.checkpoints);
            assert!(!restored.video_follow_live);
            assert_eq!(restored.video_options.ffmpeg, "this-machines-ffmpeg");
        }
    }

    fn input(events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 700.0),
            )),
            events,
            ..Default::default()
        }
    }

    #[test]
    fn headless_ui_schedules_a_view_and_scroll_zooms_the_canvas() {
        let context = egui::Context::default();
        let mut studio = Studio::with_context(&context);
        let initial = context.run_ui(input(vec![]), |ui| studio.draw(ui));
        assert!(!initial.shapes.is_empty());
        assert!(studio.render_size.0 > 100 && studio.render_size.1 > 100);
        let generation = studio.generation.load(Ordering::Relaxed);
        let pointer = egui::pos2(700.0, 350.0);
        let _ = context.run_ui(input(vec![egui::Event::PointerMoved(pointer)]), |ui| {
            studio.draw(ui)
        });
        let _ = context.run_ui(
            input(vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, 120.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            }]),
            |ui| studio.draw(ui),
        );
        assert!(studio.view.zoom > 0.0, "scroll should zoom into the canvas");
        assert!(studio.generation.load(Ordering::Relaxed) > generation);
    }

    #[test]
    fn minimizing_cancels_once_and_restoring_requests_a_fresh_render() {
        let context = egui::Context::default();
        let mut studio = Studio::with_context(&context);
        studio.schedule(64, 64);
        let before = studio.generation.load(Ordering::Relaxed);
        studio.set_minimized(true);
        assert_eq!(studio.generation.load(Ordering::Relaxed), before + 1);
        assert!(!studio.rendering);
        studio.set_minimized(true);
        assert_eq!(studio.generation.load(Ordering::Relaxed), before + 1);
        studio.set_minimized(false);
        assert!(studio.needs_render);
    }

    #[test]
    fn pan_sliders_preserve_deep_zoom_precision() {
        let context = egui::Context::default();
        let mut studio = Studio::with_context(&context);
        studio.view = deep_preset();
        let before_re = studio.view.re.clone();
        let before_im = studio.view.im.clone();
        let span = studio.view.span();
        studio.pan_by_slider(0.5, -0.25);
        assert_eq!(studio.view.re, before_re.add(&Fixed::from_f64(span * 0.5)));
        assert_eq!(
            studio.view.im,
            before_im.add(&Fixed::from_f64(span * -0.25))
        );
        assert_eq!(studio.view.re.to_f64(), before_re.to_f64());
        assert_eq!(studio.view.im.to_f64(), before_im.to_f64());
        assert!(studio.needs_render);
    }

    #[test]
    fn coordinate_drag_handle_moves_the_exact_deep_coordinate() {
        let context = egui::Context::default();
        let mut studio = Studio::with_context(&context);
        studio.view = deep_preset();
        studio.sync_coordinates();
        let original = studio.view.re.clone();
        let mut rect = egui::Rect::NOTHING;
        let _ = context.run_ui(input(vec![]), |ui| {
            rect = studio.coordinate_row(ui, true).rect;
        });
        let start = rect.center();
        let moved = start + egui::vec2(24.0, 0.0);
        let _ = context.run_ui(
            input(vec![
                egui::Event::PointerMoved(start),
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]),
            |ui| {
                let _ = studio.coordinate_row(ui, true);
            },
        );
        let _ = context.run_ui(input(vec![egui::Event::PointerMoved(moved)]), |ui| {
            let _ = studio.coordinate_row(ui, true);
        });
        let _ = context.run_ui(
            input(vec![egui::Event::PointerButton {
                pos: moved,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }]),
            |ui| {
                let _ = studio.coordinate_row(ui, true);
            },
        );
        assert_ne!(studio.view.re, original);
        assert_eq!(studio.view.re.to_f64(), original.to_f64());
        assert!(!studio.coordinate_dirty);
    }

    #[test]
    fn invalid_coordinate_edits_are_not_discarded_by_dragging() {
        let context = egui::Context::default();
        let mut studio = Studio::with_context(&context);
        let original = studio.view.re.clone();
        studio.coordinate_re = "not a number".into();
        studio.coordinate_dirty = true;
        studio.drag_coordinate(true, 20.0);
        assert_eq!(studio.view.re, original);
        assert_eq!(studio.coordinate_re, "not a number");
        assert!(studio.coordinate_error.is_some());
    }

    #[test]
    fn all_original_locations_fit_the_supported_zoom_range() {
        for index in 0..9 {
            let view = upstream_preset(index);
            assert!((0.0..=MAX_ZOOM).contains(&view.zoom));
            assert!(view.re.to_f64().is_finite());
            assert!(view.im.to_f64().is_finite());
        }
    }

    #[test]
    fn dragging_a_formula_slider_updates_the_render_worker() {
        let context = egui::Context::default();
        let mut studio = Studio::with_context(&context);
        studio.formula.load(Some(crate::formula::JULIA.settings()));
        studio.iterations = 96;
        let draw = |studio: &mut Studio, ui: &mut egui::Ui| {
            studio.formula_controls(ui);
            if studio.needs_render {
                studio.schedule(96, 64);
            }
        };
        let layout = context.run_ui(input(vec![]), |ui| draw(&mut studio, ui));
        let before = studio
            .receiver
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        let b_label = layout
            .shapes
            .iter()
            .find_map(|entry| match &entry.shape {
                egui::Shape::Text(text) if text.galley.job.text == "b" => Some(text.pos.y),
                _ => None,
            })
            .expect("Julia parameter b has a label");
        let slider = layout
            .shapes
            .iter()
            .find_map(|entry| match &entry.shape {
                egui::Shape::Rect(shape)
                    if shape.rect.top() > b_label
                        && (100.0..=200.0).contains(&shape.rect.width())
                        && shape.rect.height() < 15.0 =>
                {
                    Some(shape.rect)
                }
                _ => None,
            })
            .expect("Julia parameter b has a slider");
        let pointer = slider.left_center() + egui::vec2(slider.width() * 0.25, 0.0);
        for pressed in [true, false] {
            let _ = context.run_ui(
                input(vec![
                    egui::Event::PointerMoved(pointer),
                    egui::Event::PointerButton {
                        pos: pointer,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]),
                |ui| draw(&mut studio, ui),
            );
        }
        assert!(studio.formula.parameters()[1].value < 0.0);
        let after = studio
            .receiver
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert!(after.generation > before.generation);
        assert_ne!(after.values, before.values);
    }

    #[test]
    fn scrubbing_the_timeline_renders_the_same_geometry_as_video() {
        use crate::timeline::Position;

        let context = egui::Context::default();
        let mut studio = Studio::with_context(&context);
        studio.formula.load(Some(crate::formula::JULIA.settings()));
        studio.timeline.open = true;
        studio.quality = 0.25;
        studio.iterations = 96;
        studio.video_options.fps = 9;
        studio.video_options.seconds = 1;
        for (name, start, middle, end) in [("a", -0.123, -0.42, -0.61), ("b", 0.745, 0.5, 0.29)] {
            studio
                .timeline
                .tracks
                .set_key(name, Position::START, start)
                .unwrap();
            studio
                .timeline
                .tracks
                .set_key(name, Position::from_fraction(0.5), middle)
                .unwrap();
            studio
                .timeline
                .tracks
                .set_key(name, Position::END, end)
                .unwrap();
        }

        let output = context.run_ui(input(vec![]), |ui| studio.draw(ui));
        let scrub_label = output
            .shapes
            .iter()
            .find_map(|entry| match &entry.shape {
                egui::Shape::Text(text) if text.galley.job.text == "Scrub" => {
                    Some(text.pos.y + text.galley.rect.center().y)
                }
                _ => None,
            })
            .expect("the timeline shows a scrub control");
        let rail = output
            .shapes
            .iter()
            .find_map(|entry| match &entry.shape {
                egui::Shape::Rect(shape)
                    if shape.rect.width() > 250.0
                        && shape.rect.height() < 14.0
                        && (shape.rect.center().y - scrub_label).abs() < 8.0 =>
                {
                    Some(shape.rect)
                }
                _ => None,
            })
            .expect("the scrub control has a visible rail");
        let pointer = rail.left_center() + egui::vec2(rail.width() * 0.68, 0.0);
        for pressed in [true, false] {
            let _ = context.run_ui(
                input(vec![
                    egui::Event::PointerMoved(pointer),
                    egui::Event::PointerButton {
                        pos: pointer,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]),
                |ui| studio.draw(ui),
            );
        }
        assert!(studio.timeline.preview);
        let at = studio.timeline.position;
        assert!(at > Position::START && at < Position::END);
        assert_eq!(studio.timeline.tracks.track("a").unwrap().keys().len(), 3);

        let generation = studio.generation.load(Ordering::Relaxed);
        let deadline = Instant::now() + Duration::from_secs(5);
        let displayed = if let Some(image) = studio
            .rendered
            .take()
            .filter(|image| image.generation == generation && !image.preview)
        {
            image
        } else {
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                let image = studio.receiver.recv_timeout(remaining).unwrap();
                if image.generation == generation && !image.preview {
                    break Arc::new(image);
                }
            }
        };
        let video = studio.video_request(studio.formula.active().unwrap());
        let (view, formula) = video.geometry_at(at);
        let expected = RenderRequest {
            generation,
            view,
            formula,
            width: displayed.width,
            height: displayed.height,
            max_iterations: 96,
            samples: 1,
        };
        let expected = fractal::render(&expected, &studio.generation, false).unwrap();
        assert_eq!(displayed.values, expected.values);
    }

    #[test]
    fn editing_one_coordinate_keeps_the_others_deep_digits() {
        let context = egui::Context::default();
        let mut studio = Studio::with_context(&context);
        studio.view = deep_preset();
        studio.view.zoom = 0.0;
        studio.sync_coordinates();
        let original = studio.view.re.clone();
        studio.coordinate_im = "0.25".into();
        studio.coordinate_dirty = true;
        assert!(studio.apply_coordinate_inputs());
        assert_eq!(studio.view.re, original);
        studio.coordinate_re = "1e-230".into();
        assert!(studio.apply_coordinate_inputs());
        studio.coordinate_im = "0.875".into();
        assert!(studio.apply_coordinate_inputs());
        assert_eq!(studio.view.re, Fixed::parse("1e-230").unwrap());
    }

    #[test]
    fn autosave_failure_keeps_the_latest_snapshot_for_retry() {
        let context = egui::Context::default();
        let mut studio = Studio::with_context(&context);
        let dir = tempfile::tempdir().unwrap();
        let blocked = dir.path().join("blocked");
        std::fs::write(&blocked, b"obstacle").unwrap();
        studio.project_files.recovery = Some(blocked.join("recovery.mandelbrot"));
        studio.iterations = 115;
        studio
            .project_files
            .observe(studio.project_snapshot(), false, &context);
        studio.project_files.flush();
        assert!(studio.project_files.autosave_error.is_some());
        let path = dir.path().join("working.mandelbrot");
        studio.project_files.recovery = Some(path.clone());
        studio.project_files.flush();
        assert!(studio.project_files.autosave_error.is_none());
        assert_eq!(Project::read(&path).unwrap().scene.iterations, 115);
    }

    #[test]
    #[ignore = "requires FFmpeg with libx264 on PATH"]
    fn interrupted_export_reopens_original_settings_after_edit_and_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut studio = Studio::with_context(&ctx);
        studio.formula.load(Some(JULIA.settings()));
        studio.video_options.width = 320;
        studio.video_options.height = 180;
        studio.video_options.fps = 24;
        studio.video_options.seconds = 2;
        studio.video_options.zoom_change = 0.5;
        studio.video_options.checkpoints = true;
        studio.video_options.output = dir.path().join("test.mp4").to_string_lossy().into_owned();
        studio.iterations = 128;
        studio.start_video(&ctx, VideoJob::Export);
        studio.iterations = 1000;
        let folder = dir.path().join("test.mp4.frames");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !folder.join("frame-00000.crc").is_file() {
            studio.receive_video();
            if let Some(pending) = studio.checked.take() {
                assert!(pending.report.problem.is_none());
                studio.confirm_export(&ctx, *pending);
            }
            assert!(
                studio.active_video.is_some() && Instant::now() < deadline,
                "{}",
                studio.video_status
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        drop(studio);
        assert!(!dir.path().join("test.mp4").exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        let mut snapshot = Project::read(&folder.join("resume.mandelbrot")).unwrap();
        let request = snapshot.checkpoint_request().unwrap();
        assert_eq!(request.options.iterations, 128);
        let mut reused = 0;
        let path = video::export(
            &request,
            Some(&snapshot),
            Arc::new(VideoControl::new()),
            |progress| reused = progress.reused,
        )
        .unwrap();
        assert!(reused > 0 && path.is_file());
    }

    #[test]
    fn video_controls_report_a_missing_encoder_without_blocking_the_ui() {
        let context = egui::Context::default();
        let mut studio = Studio::with_context(&context);
        let directory = tempfile::tempdir().unwrap();
        studio.video_options.ffmpeg = directory
            .path()
            .join("missing-ffmpeg")
            .to_string_lossy()
            .into_owned();
        studio.video_options.output = directory
            .path()
            .join("video.mp4")
            .to_string_lossy()
            .into_owned();
        let result = context.run_ui(input(vec![]), |ui| studio.video_controls(ui));
        assert!(!result.shapes.is_empty());
        studio.start_video(&context, VideoJob::Export);
        assert!(studio.active_video.is_some());
        let deadline = Instant::now() + Duration::from_secs(5);
        while studio.active_video.is_some() && Instant::now() < deadline {
            studio.receive_video();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(studio.active_video.is_none());
        assert!(studio.video_status.contains("Could not start FFmpeg"));
        assert!(!directory.path().join("video.mp4").exists());
    }
}
