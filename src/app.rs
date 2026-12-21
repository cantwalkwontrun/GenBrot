mod appearance;
#[cfg(all(test, not(debug_assertions)))]
mod benchmark_8k;
mod cinema_controls;
mod colour_worker;
mod dialogue;
use appearance::Appearance;
use dialogue::{Departure, Prompt, brand_icon};
mod editing;
mod formula_editor;
mod formula_generator;
mod gallery;
mod icons;
mod library;
mod menu;
use menu::Mark;
mod motion;
mod navigation;
mod output;
mod path_overlay;
mod performance;
mod project_files;
mod queue;
mod recovery;
#[cfg(test)]
mod regression;
mod still;
mod tiles;
mod timeline_editor;
mod updates;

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

pub fn brand_icon_data() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/genbrot.png"))
        .expect("embedded app icon")
}

enum VideoEvent {
    Progress(video::ExportProgress),
    Repair(u64, u64),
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
        lens: Default::default(),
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

#[derive(Clone)]
struct RenderJob {
    tiles: Option<tiles::Plan>,
    coarse_pass: bool,
    backend: Backend,
    request: RenderRequest,
    fade: Option<(View, Option<Formula>, f32)>,
}

type Fade = Option<(Arc<Rendered>, f32)>;

impl RenderJob {
    fn render(
        &self,
        request: &RenderRequest,
        generation: &AtomicU64,
        preview: bool,
    ) -> Option<(Rendered, Fade)> {
        let mut image = if !preview && let Some(tiles) = &self.tiles {
            tiles.render(self.backend, request, generation)?
        } else {
            fractal::render_on(self.backend, request, generation, preview)?
        };
        let fade = if let Some((view, formula, weight)) = &self.fade {
            let first = RenderRequest {
                view: view.clone(),
                formula: formula.clone(),
                ..request.clone()
            };
            let first = fractal::render_on(self.backend, &first, generation, preview)?;
            image.elapsed += first.elapsed;
            if first.renderer != image.renderer {
                image.renderer = format!("{} + {}", image.renderer, first.renderer);
            }
            Some((Arc::new(first), *weight))
        } else {
            None
        };
        Some((image, fade))
    }
}

struct PanDrag {
    horizontal: bool,
    range: f64,
    other: f64,
    latch: Option<f64>,
}

pub struct Studio {
    performance: performance::Performance,
    appearance: Appearance,
    appearance_saved: Appearance,
    appearance_retry: Option<Instant>,
    zoom_drag_range: Option<f64>,
    navigation: navigation::Navigation,
    ornament: Option<TextureHandle>,
    sidebar_tab: usize,
    video_open: bool,
    pad_drafts: bool,
    fit_target: f64,
    view: View,
    project_files: ProjectFiles,
    #[cfg(windows)]
    tray: Option<crate::tray::Icon>,
    about_open: bool,
    updates: updates::Updates,
    prompt: Option<Prompt>,
    closing: bool,
    formula: FormulaEditor,
    gallery: Gallery,
    // The centre survives pointer release. Only an active slider gesture
    // affects motion quality and freezes the slider's scale.
    follow_path: bool,
    linked_points: [bool; 2],
    pan_centre: Option<(Fixed, Fixed)>,
    pan_drag: Option<PanDrag>,
    iterations: u32,
    quality: f32,
    preview_width: Option<usize>,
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
    coordinate_conflict: bool,
    coordinate_drag_sensitivity: f64,
    library: library::Browser,
    selected_colour_stop: usize,
    include_move: bool,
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
    motion: motion::Panel,
    timeline: TimelineEditor,
    history: editing::History,
    mapping: Option<editing::Mapping>,
    requested_timeline_time: Option<f64>,
    rendered_timeline_time: Option<f64>,
    requested_grid: Option<Timing>,
    rendered_grid: Option<Timing>,
    displayed: Option<Arc<colour_worker::Frame>>,
    png_worker: Option<std::thread::JoinHandle<Result<std::path::PathBuf, String>>>,
    png_status: String,
    still: still::Settings,
    fast_preview: bool,
    video_status: String,
    video_progress: f32,
    queue: queue::Queue,
    recovery_browser: Option<recovery::Browser>,
    active_video: Option<ActiveVideo>,
    checked: Option<Box<output::CheckedJob>>,
    inspect: output::Inspector,
    tiles: tiles::CanvasTiles,
    loupe: output::Loupe,
    show_loupe: bool,
    path_overlay: path_overlay::Overlay,
    status: String,
    texture: Option<TextureHandle>,
    rendered: Option<Arc<Rendered>>,
    colour_worker: colour_worker::ColourWorker,
    canvas_size: Option<[usize; 2]>,
    render_size: (usize, usize),
    detail_size: (usize, usize),
    preview_info: String,
    needs_render: bool,
    needs_colour: bool,
    rendering: bool,
    was_minimized: bool,
    generation: Arc<AtomicU64>,
    fade: Fade,
    sender: mpsc::Sender<RenderJob>,
    receiver: mpsc::Receiver<(Rendered, Fade)>,
}

impl Studio {
    pub fn new(cc: &eframe::CreationContext<'_>, interactive: bool) -> Self {
        let mut app = Self::with_context(&cc.egui_ctx);
        if interactive {
            app.updates.init();
        }
        if interactive && app.appearance.check_updates {
            app.updates.start(&cc.egui_ctx, false);
        }
        #[cfg(windows)]
        if interactive {
            app.tray = crate::tray::Icon::attach(cc);
            if app.tray.is_none() {
                app.project_files.status = "Windows notification icon unavailable.".into();
            }
            return app;
        }
        app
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
        let (sender, jobs) = mpsc::channel::<RenderJob>();
        let (results, receiver) = mpsc::channel::<(Rendered, Fade)>();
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
                    let job = &pending.request;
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
                    if pending.coarse_pass
                        && (factor < 1.0 || job.samples > 1 || job.max_iterations > preview_limit)
                    {
                        let mut preview = job.clone();
                        preview.width = ((job.width as f64 * factor).round() as usize).max(1);
                        preview.height = ((job.height as f64 * factor).round() as usize).max(1);
                        preview.samples = 1;
                        preview.max_iterations = preview.max_iterations.min(preview_limit);
                        if let Some(image) = pending.render(&preview, &worker_generation, true) {
                            if results.send(image).is_err() {
                                break;
                            }
                            context.request_repaint();
                        }
                    }
                    if let Some(image) = pending.render(job, &worker_generation, false) {
                        if results.send(image).is_err() {
                            break;
                        }
                        context.request_repaint();
                    }
                }
            })
            .expect("could not start rendering thread");
        let mut app = Self {
            performance: Default::default(),
            appearance,
            appearance_saved: appearance,
            appearance_retry: None,
            zoom_drag_range: None,
            navigation: navigation::Navigation::default(),
            ornament: None,
            sidebar_tab: 0,
            video_open: false,
            pad_drafts: true,
            fit_target: 10.0,
            view: View::default(),
            project_files: ProjectFiles::default(),
            #[cfg(windows)]
            tray: None,
            about_open: false,
            updates: updates::Updates::default(),
            prompt: None,
            closing: false,
            formula: FormulaEditor::default(),
            gallery: Gallery::default(),
            follow_path: false,
            linked_points: [true; 2],
            pan_centre: None,
            pan_drag: None,
            iterations: 600,
            quality: 1.0,
            preview_width: None,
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
            coordinate_conflict: false,
            coordinate_drag_sensitivity: 0.002,
            library: if cfg!(test) {
                library::Browser::default()
            } else {
                library::Browser::load(
                    preset_store
                        .as_ref()
                        .map(|p| p.with_file_name("palettes.json")),
                )
            },
            selected_colour_stop: 0,
            include_move: true,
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
            motion: motion::Panel::default(),
            timeline: TimelineEditor::default(),
            history: editing::History::default(),
            mapping: None,
            requested_timeline_time: None,
            rendered_timeline_time: None,
            requested_grid: None,
            rendered_grid: None,
            displayed: None,
            png_worker: None,
            still: still::Settings::default(),
            png_status: String::new(),
            fast_preview: false,
            video_status: String::new(),
            video_progress: 0.0,
            queue: queue::Queue::default(),
            recovery_browser: None,
            active_video: None,
            checked: None,
            inspect: output::Inspector::default(),
            tiles: tiles::CanvasTiles::new(ctx),
            loupe: Default::default(),
            show_loupe: false,
            path_overlay: Default::default(),
            status: "Preparing first view".into(),
            texture: None,
            rendered: None,
            fade: None,
            colour_worker: colour_worker::ColourWorker::new(ctx),
            canvas_size: None,
            render_size: (0, 0),
            detail_size: (0, 0),
            preview_info: String::new(),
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
        self.coordinate_conflict = false;
    }

    fn sync_coordinates_if_clean(&mut self) {
        if !self.coordinate_dirty {
            self.sync_coordinates();
        } else {
            self.coordinate_conflict = true;
        }
    }

    fn parse_coordinate_inputs(&self) -> Result<(Fixed, Fixed), &'static str> {
        let re = Fixed::parse(&self.coordinate_re)?;
        let im = Fixed::parse(&self.coordinate_im)?;
        if re.to_f64().abs() < 1_000_000.0 && im.to_f64().abs() < 1_000_000.0 {
            Ok((re, im))
        } else {
            Err("Coordinates must be within ±1,000,000.")
        }
    }

    fn coordinates_resolved(&mut self) -> bool {
        if self.coordinate_conflict {
            let message = "The view changed after a coordinate edit. In Precise coordinates, choose Apply or Use current.";
            self.coordinate_error = Some(message.into());
            self.project_files.status = message.into();
            return false;
        }
        true
    }

    fn apply_coordinate_inputs(&mut self) -> bool {
        if !self.coordinates_resolved() {
            return false;
        }
        match self.parse_coordinate_inputs() {
            Ok((re, im)) => {
                self.view.re = re;
                self.view.im = im;
                self.reset_pan_sliders();
                self.needs_render = true;
                self.sync_coordinates();
                true
            }
            Err(error) => {
                self.coordinate_error = Some(error.into());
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
            let step = amount * self.view.span();
            let (re, im) = if real { (step, 0.) } else { (0., step) };
            self.translate_live(re, im);
        }
    }

    fn remember_pan_centre(&mut self) {
        self.pan_centre
            .get_or_insert_with(|| (self.view.re.clone(), self.view.im.clone()));
    }

    // Offsets are measured in canvas heights, in the current camera's axes.
    // Subtract before conversion so deep-zoom pans survive beyond f64 precision.
    fn pan_offsets(&self) -> [f64; 2] {
        let Some((re, im)) = &self.pan_centre else {
            return [0.; 2];
        };
        let span = self.view.span();
        let offsets = self.colours.camera.lens(None).inverse(
            self.view.re.sub(re).to_f64() / span,
            self.view.im.sub(im).to_f64() / span,
        );
        // A round trip through a rotated lens can leave a few ulps on the
        // stationary axis. A centred rail must still return to the exact origin.
        let noise = offsets[0].abs().max(offsets[1].abs()) * 16. * f64::EPSILON;
        offsets.map(|v| if v.abs() <= noise { 0. } else { v })
    }

    fn pan_control(&mut self, ui: &mut egui::Ui, horizontal: bool) {
        ui.label(if horizontal {
            "Pan left / right"
        } else {
            "Pan down / up"
        });
        let pointer = ui.input(|i| i.pointer.primary_down() || i.pointer.primary_released());
        let [x, y] = self.pan_offsets();
        let (previous, other) = if horizontal { (x, y) } else { (y, x) };
        let drag = self
            .pan_drag
            .as_ref()
            .filter(|d| d.horizontal == horizontal);
        // Leave room for another drag even after moving many screens.
        let range = drag.map_or_else(|| (previous.abs() + 0.2).max(1.), |d| d.range);
        let other = drag.map_or(other, |d| d.other);
        let mut latch = drag.and_then(|d| d.latch);
        let snap = range * (12. / ui.spacing().slider_width.max(1.) as f64).clamp(0.02, 0.10);
        let (response, next) = navigation::rail(ui, previous, -range..=range, drag.is_some());
        let value = if pointer
            && (next != previous || latch.is_some())
            && (next.abs() <= snap
                || (drag.is_some() && previous * next < 0.)
                || latch.is_some_and(|x| (next - x).abs() < snap))
        {
            if previous * next < 0. {
                latch = Some(next);
            }
            0.
        } else {
            latch = None;
            next
        };
        let response = response.on_hover_text(format!(
            "Camera offset {value:+.3} view heights. Drag the preview or this slider to pan."
        ));
        let centre = response.rect.center();
        ui.painter().vline(
            centre.x,
            centre.y - 9.0..=centre.y + 9.0,
            egui::Stroke::new(1.5, self.appearance.theme.accent()),
        );
        if response.is_pointer_button_down_on()
            && !navigation::cancelled(ui.ctx())
            && (drag.is_some() || ui.input(|i| i.pointer.primary_pressed()))
        {
            self.pan_drag = Some(PanDrag {
                horizontal,
                range,
                other,
                latch,
            });
        } else if self
            .pan_drag
            .as_ref()
            .is_some_and(|d| d.horizontal == horizontal)
        {
            self.pan_drag = None;
        }
        if value != previous && ui.input(|i| i.focused) {
            let (x, y) = if horizontal {
                (value, other)
            } else {
                (other, value)
            };
            self.set_pan_offsets(x, y);
        }
    }

    fn set_pan_offsets(&mut self, horizontal: f64, vertical: f64) {
        let (re, im) = self
            .pan_centre
            .get_or_insert_with(|| (self.view.re.clone(), self.view.im.clone()));
        let span = self.view.span();
        let [x, y] = self.colours.camera.lens(None).map(horizontal, vertical);
        let next_re = re.add(&Fixed::from_f64(x * span));
        let next_im = im.add(&Fixed::from_f64(y * span));
        self.commit_pan(next_re, next_im);
    }

    fn commit_pan(&mut self, re: Fixed, im: Fixed) -> bool {
        if (self.view.re == re && self.view.im == im)
            || re.to_f64().abs() >= 1_000_000.
            || im.to_f64().abs() >= 1_000_000.
        {
            return false;
        }
        if self.follow_path
            && !self.shift_captures(
                &re.sub(&self.view.re),
                &im.sub(&self.view.im),
                self.linked_points,
            )
        {
            return false;
        }
        self.remember_pan_centre();
        self.view.re = re;
        self.view.im = im;
        self.needs_render = true;
        self.sync_coordinates_if_clean();
        true
    }

    fn translate_live(&mut self, x: f64, y: f64) -> bool {
        let mut next = self.view.clone();
        next.translate(x, y) && self.commit_pan(next.re, next.im)
    }

    fn pan_by(&mut self, horizontal: f64, vertical: f64) -> bool {
        let span = self.view.span();
        let [x, y] = self.colours.camera.lens(None).map(horizontal, vertical);
        self.translate_live(x * span, y * span)
    }

    fn reset_pan_sliders(&mut self) {
        self.pan_centre = None;
        self.pan_drag = None;
    }

    fn zoom_limit(&self) -> f64 {
        if self.formula.enabled {
            MAX_FORMULA_ZOOM
        } else {
            MAX_ZOOM
        }
    }

    fn clear_incompatible_captures(&mut self) {
        if self
            .video_start
            .iter()
            .chain(&self.video_end)
            .any(|v| v.zoom > self.zoom_limit())
        {
            let limit = self.zoom_limit();
            self.video_start = self.video_start.take().filter(|v| v.zoom <= limit);
            self.video_end = self.video_end.take().filter(|v| v.zoom <= limit);
            self.project_files.status =
                "Incompatible camera captures cleared. Undo restores them.".into();
        }
    }
    fn formula_controls(&mut self, ui: &mut egui::Ui) {
        let enabled = self.formula.enabled;
        let changes = self.formula.show(ui);
        if !enabled && self.formula.enabled {
            self.clear_incompatible_captures();
        }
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
            timing: self.video_timing(),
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
        // A gallery can stay open across edits. A tile owns the palette,
        // but must never roll the project's motion or effects back in time.
        let mut colours = choice.scene.colours;
        colours.camera = std::mem::take(&mut self.colours.camera);
        colours.effects = std::mem::take(&mut self.colours.effects);
        self.colours = colours;
        self.clear_incompatible_captures();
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
            let motion = choice.scene.colours.has_motion();
            let preset = UserPreset {
                camera_move: None,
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
                timeline: motion.then_some(SavedTimeline {
                    fps: choice.scene.timing.fps,
                    seconds: choice.scene.timing.seconds,
                    tracks: Default::default(),
                }),
            };
            let updated = presets::change(path, presets::Change::Add(&preset))?;
            self.selected_preset = Some(updated.len() - 1);
            self.user_presets = updated;
            self.preset_error = None;
            Ok(())
        })();
        self.gallery.action_status = match result {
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
                lens: Default::default(),
                re: Fixed::parse("-0.743643887037151").unwrap(),
                im: Fixed::parse("0.131825904205330").unwrap(),
                zoom: 3.0,
            },
            "Elephant valley" => View {
                lens: Default::default(),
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
        self.fast_preview = self.preview_moving();
        let reduced = self.fast_preview && self.appearance.fast_motion;
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let mut fade = None;
        let (view, formula, max_iterations, samples) = if self.timeline.preview {
            let video = self.video_request(formula);
            let position = self.timeline.preview_position(video.timing());
            self.requested_timeline_time = Some(video.timing().seconds_at(position));
            self.requested_grid = Some(video.timing());
            if !video.camera_within_formula_limit() {
                self.timeline.pause();
                self.status =
                    "A camera capture is too deep for this formula. Clear it in Video Export."
                        .into();
                self.rendering = false;
                self.needs_render = false;
                return;
            }
            let sample = video.options.sample(video.timing().frame(position));
            let weight = sample.blend;
            let position = sample.position;
            if sample.transition() {
                let (view, formula) = video.geometry_at(crate::timeline::Position::START);
                fade = Some((view, formula, weight));
            }
            let (view, formula) = video.geometry_at(position);
            let iterations = video.options.iterations;
            let detail = if !reduced {
                (iterations, video.options.samples)
            } else if formula.is_none() && view.zoom >= 9.0 {
                (iterations.min(150_000), 1)
            } else {
                (iterations.min(128), 1)
            };
            (view, formula, detail.0, detail.1)
        } else {
            self.requested_timeline_time = None;
            self.requested_grid = None;
            let (iterations, samples) = if reduced {
                let limit = if formula.is_some() {
                    128
                } else if self.view.zoom >= 9.0 {
                    150_000
                } else {
                    600
                };
                (self.iterations.min(limit), 1)
            } else {
                (self.iterations, self.samples)
            };
            (
                self.view.clone().with_camera(&self.colours.camera),
                formula,
                iterations,
                samples,
            )
        };
        let full_samples = samples;
        let samples = if self.preview_width.is_some() {
            still::fitting_samples(width, height, samples, fade.is_some())
        } else {
            samples
        };
        let job = RenderRequest {
            camera_aspect: if self.timeline.preview {
                Some(self.video_options.width as f64 / self.video_options.height as f64)
            } else {
                self.canvas_size.map(|[w, h]| w as f64 / h as f64)
            },
            generation,
            view,
            formula,
            width,
            height,
            max_iterations,
            samples,
        };
        let check = job.check_precision().and_then(|()| {
            if let Some((view, formula, _)) = &fade {
                RenderRequest {
                    view: view.clone(),
                    formula: formula.clone(),
                    ..job.clone()
                }
                .check_precision()?;
            }
            Ok(())
        });
        if let Err(message) = check {
            self.timeline.pause();
            self.status = message;
            self.rendering = false;
            self.needs_render = false;
            return;
        }
        self.navigation.requested = Some(job.view.clone());
        let tiles = if !self.appearance.fast_motion
            && !self.timeline.preview
            && job.width * job.height >= 1_000_000
            && !self.animate
        {
            let mut colours = self.colours.clone();
            colours.phase = (colours.phase + self.colour_motion).rem_euclid(1.);
            Some(self.tiles.plan(
                &job,
                self.displayed.as_deref(),
                colours,
                self.library.vision,
            ))
        } else {
            None
        };
        let job = RenderJob {
            tiles,
            coarse_pass: self.appearance.fast_motion && !(self.appearance.adaptive && reduced),
            backend: self.backend,
            request: job,
            fade,
        };
        let mut still = job.clone();
        still.tiles = None;
        still.request.samples = full_samples;
        self.still.source = Some(still);
        self.performance.start_frame(generation, reduced);
        if self.sender.send(job).is_ok() {
            self.rendering = true;
            self.status = "Rendering preview…".into();
        } else {
            self.rendering = false;
            self.status = "Render worker stopped".into();
        }
        self.needs_render = false;
    }

    fn receive(&mut self) {
        while let Ok((image, fade)) = self.receiver.try_recv() {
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
            self.fade = fade;
            self.rendered = Some(Arc::new(image));
            self.navigation
                .rendered
                .clone_from(&self.navigation.requested);
            self.rendered_timeline_time = self.requested_timeline_time;
            self.rendered_grid = self.requested_grid;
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
            |seconds| {
                let timing = self.rendered_grid.unwrap_or_else(|| self.video_timing());
                let frame = (seconds * timing.fps as f64).round() as u32;
                let (frame, seconds) = if self.video_options.blend_weight(frame) == 1. {
                    (0, 0.)
                } else {
                    (frame, seconds)
                };
                let mut c =
                    video::colour_at(&self.colours, self.video_options.colour_speed, seconds);
                c.effects.at(timing.position(frame), frame);
                c
            },
        )
    }

    fn update_texture(&mut self, context: &egui::Context) {
        if let Some((frame, colour_image, compute, vision)) = self.colour_worker.poll()
            && vision == self.library.vision
            && (self.timeline.is_moving() || self.animate || frame.colours == self.image_colours())
            && self.rendered.as_ref().is_some_and(|latest| {
                let current =
                    latest.generation == frame.generation && latest.preview == frame.preview;
                let same_mode = frame.time.is_some() == self.timeline.preview;
                let latest_request = frame.generation == self.generation.load(Ordering::Relaxed);
                same_mode
                    && ((self.appearance.fast_motion && self.preview_moving())
                        || (current
                            && (!self.needs_render || self.preview_moving())
                            && latest_request
                            && (self.appearance.fast_motion || !frame.preview)))
            })
        {
            self.loupe = Default::default();
            self.performance
                .finish_frame(&frame, &self.appearance, compute);
            self.performance.shown_grid = self.rendered_grid;
            self.displayed = Some(Arc::new(frame));
            self.navigation
                .displayed
                .clone_from(&self.navigation.colouring);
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
            self.navigation
                .colouring
                .clone_from(&self.navigation.rendered);
            let colours = self.image_colours();
            let cached = self
                .tiles
                .take_rgba(image.generation, &colours, self.library.vision);
            self.colour_worker.submit(
                Arc::clone(image),
                colours,
                self.library.vision,
                self.rendered_timeline_time,
                self.fade.clone().map(|(image, weight)| {
                    (image, weight, {
                        let mut c = self.colours.clone();
                        c.effects.at(crate::timeline::Position::START, 0);
                        c
                    })
                }),
                cached,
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

    fn start_png(&mut self, frame: Arc<colour_worker::Frame>, path: std::path::PathBuf) {
        self.write_png(path, move |path| {
            frame.save_png(path).map_err(|e| e.to_string())
        });
    }

    fn write_png(
        &mut self,
        path: std::path::PathBuf,
        save: impl FnOnce(&std::path::Path) -> Result<(), String> + Send + 'static,
    ) {
        let worker = std::thread::Builder::new()
            .name("save-png".into())
            .spawn(move || {
                if crate::project::is_checkpoint(&path) {
                    return Err("Choose a PNG path outside the protected video checkpoints.".into());
                }
                let folder = path.parent().ok_or("Invalid PNG destination")?;
                std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
                let dest = video::publication_path(&path)?;
                let folder = dest.parent().ok_or("Missing PNG folder")?;
                let file = tempfile::Builder::new()
                    .suffix(".png")
                    .tempfile_in(folder)
                    .map_err(|e| e.to_string())?;
                save(file.path())?;
                file.as_file().sync_all().map_err(|e| e.to_string())?;
                file.persist(&dest).map_err(|e| e.to_string())?;
                Ok(path)
            });
        match worker {
            Ok(handle) => {
                self.png_worker = Some(handle);
                self.png_status = "Saving PNG…".into();
            }
            Err(error) => {
                self.still.progress = None;
                self.png_status = format!("Couldn't save PNG. {error}");
            }
        }
    }

    fn receive_png(&mut self, context: &egui::Context) {
        if let Some(worker) = &self.png_worker {
            if !worker.is_finished() {
                context.request_repaint_after(Duration::from_millis(50));
                return;
            }
            let result = self.png_worker.take().unwrap().join();
            self.still.progress = None;
            self.png_status = match result {
                Ok(Ok(path)) => format!("PNG saved to {}", path.display()),
                Ok(Err(error)) if error == "Cancelled" => "PNG export cancelled.".into(),
                Ok(Err(error)) => format!("Couldn't save PNG. {error}"),
                Err(_) => "Couldn't save PNG. The image worker stopped.".into(),
            };
        }
    }

    fn save_user_preset(&mut self) {
        let (real, imaginary) = if self.coordinate_dirty {
            if !self.coordinates_resolved() {
                return;
            }
            match self.parse_coordinate_inputs() {
                Ok((re, im)) => (re.storage_decimal(), im.storage_decimal()),
                Err(e) => {
                    self.coordinate_error = Some(e.into());
                    return;
                }
            }
        } else {
            (
                self.view.re.storage_decimal(),
                self.view.im.storage_decimal(),
            )
        };
        if self.preset_load_failed || !self.formula.can_render() {
            return;
        }
        let name = self.preset_name.trim();
        if name.is_empty() || name.chars().count() > 80 {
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
        let v = &self.video_options;
        let camera_move = self.include_move.then(|| presets::CameraMove {
            colour_speed: Some(v.colour_speed),
            start: self.video_start.as_ref().map(SavedView::from),
            end: self.video_end.as_ref().map(SavedView::from),
            zoom_change: v.zoom_change,
            smooth: v.smooth_camera,
            focal: v.focal_path,
            ping_pong: v.ping_pong,
            repeats: v.repeat_count,
            blend: v.blend_frames,
        });
        let timeline = (camera_move.is_some() || !tracks.is_empty() || self.colours.has_motion())
            .then_some(SavedTimeline {
                fps: self.video_options.fps,
                seconds: self.video_options.seconds,
                tracks,
            });
        let preset = UserPreset {
            camera_move,
            name: name.to_owned(),
            real,
            imaginary,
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
                if self.coordinate_dirty {
                    self.apply_coordinate_inputs();
                }
                self.user_presets = updated;
                self.selected_preset = Some(self.user_presets.len() - 1);
                self.preset_error = None;
                self.preset_name.clear();
            }
            Err(error) => self.preset_error = Some(format!("Could not save preset: {error}")),
        }
    }

    fn load_user_preset(&mut self, index: usize) {
        if self.confirm_change(Departure::Preset(index)) {
            self.apply_user_preset(index);
        }
    }

    fn apply_user_preset(&mut self, index: usize) {
        if let Some(preset) = self.user_presets.get(index).cloned() {
            match preset.view() {
                Ok(view) => {
                    self.timeline.pause();
                    self.view = view;
                    self.follow_path = false;
                    self.video_start = None;
                    self.video_end = None;
                    self.video_options.zoom_change = 0.;
                    if let Some(m) = preset.camera_move {
                        self.video_start = m.start.and_then(|v| v.view().ok());
                        self.video_end = m.end.and_then(|v| v.view().ok());
                        let v = &mut self.video_options;
                        if let Some(speed) = m.colour_speed {
                            v.colour_speed = speed;
                        }
                        v.zoom_change = m.zoom_change;
                        v.smooth_camera = m.smooth;
                        v.focal_path = m.focal;
                        v.ping_pong = m.ping_pong;
                        v.repeat_count = m.repeats;
                        self.video_options.blend_frames = m.blend;
                    } else {
                        self.video_options.blend_frames = 0;
                    }
                    self.formula.load(preset.formula);
                    self.timeline = TimelineEditor::default();
                    if let Some(timeline) = preset.timeline {
                        self.video_options.fps = timeline.fps;
                        self.video_options.seconds = timeline.seconds;
                        self.timeline.set_repeats(&self.video_options);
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

    // The pan reference belongs to the edit session, never a saved file.
    fn history_snapshot(&self) -> Project {
        let mut p = self.project_snapshot();
        p.pan_centre = self.pan_centre.clone();
        p.pan_links = self.follow_path.then_some(self.linked_points);
        p
    }
    fn project_snapshot(&self) -> Project {
        let view = UserPreset {
            camera_move: None,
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
        project.draft_conflict = self.coordinate_dirty.then_some(self.coordinate_conflict);
        project.inactive = self.formula.inactive.clone();
        project.custom_formula = self.formula.enabled;
        project.tracks = self.timeline.tracks.clone();
        project.playhead = self.timeline.position;
        let timing = self.video_timing();
        let index = self.timeline.output_frame(timing);
        project.repeat_frame =
            (index >= timing.frames() && index < project.video.output_frames()).then_some(index);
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
        self.formula.inactive = project.inactive;
        self.timeline = TimelineEditor::default();
        self.timeline.open = project.timeline_open || project.timeline_preview;
        self.timeline.preview = project.timeline_preview;
        self.timeline.tracks = project.tracks;
        self.timeline.position = project.playhead;
        let executable = self.video_options.ffmpeg.clone();
        self.video_options = project.video;
        self.timeline.set_repeats(&self.video_options);
        self.timeline
            .restore_repeat_frame(self.video_timing(), project.repeat_frame);
        self.video_options.ffmpeg = executable;
        self.video_follow_live = project.video_follow_live;
        self.video_start = start;
        self.video_end = end;
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.rendering = false;
        self.needs_render = true;
        self.needs_colour = true;
        self.reset_pan_sliders();
        self.pan_centre = project.pan_centre;
        self.follow_path = project.pan_links.is_some();
        self.linked_points = project.pan_links.unwrap_or([true; 2]);
        self.sync_coordinates();
        if let Some([real, imaginary]) = project.coordinate_draft {
            self.coordinate_re = real;
            self.coordinate_im = imaginary;
            self.coordinate_dirty = true;
            self.coordinate_conflict = project.draft_conflict.unwrap_or(true);
        }
        Ok(())
    }

    fn open_project(&mut self, path: std::path::PathBuf, recovery: bool) {
        if self.confirm_change(Departure::Open(path.clone(), recovery)) {
            self.read_project(path, recovery);
        }
    }

    fn read_project(&mut self, path: std::path::PathBuf, recovery: bool) {
        // Saving can replace the exact file we are about to open.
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
        self.gallery.stop();
        self.gallery = Gallery::default();
        self.mapping = None;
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
        // Validate first. Only move the camera once the write has succeeded.
        let mut snapshot = self.project_snapshot();
        if self.coordinate_dirty {
            if !self.coordinates_resolved() {
                return false;
            }
            if let Ok((re, im)) = self.parse_coordinate_inputs() {
                snapshot.scene.real = re.storage_decimal();
                snapshot.scene.imaginary = im.storage_decimal();
                snapshot.coordinate_draft = None;
                snapshot.draft_conflict = None;
            } else {
                self.project_files.status = "Fix the coordinate entry before saving.".into();
                return false;
            }
        }
        let destination = if save_as || self.project_files.path.is_none() {
            rfd::FileDialog::new()
                .add_filter("GenBrot project", &["mandelbrot"])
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
        match self.project_files.save(path.clone(), &snapshot) {
            Ok(()) => {
                if self.coordinate_dirty {
                    self.apply_coordinate_inputs();
                }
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
        if ui.add(Mark::Folder.row("Open project…")).clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("GenBrot project", &["mandelbrot"])
                .pick_file()
        {
            ui.close();
            self.open_project(path, false);
        }
        if ui.add(Mark::Save.row("Save As…")).clicked() {
            ui.close();
            self.save_project(true);
        }
        ui.separator();
        if ui.add(Mark::Restore.row("Recover autosave…")).clicked()
            && let Some(root) = crate::project::recovery_path()
        {
            ui.close();
            self.recovery_browser = Some(recovery::Browser::new(
                root.with_file_name("Recovery"),
                0,
                ui.ctx(),
            ));
        }
        if ui.add(Mark::Folder.row("Browse recovery files…")).clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Autosaves", &["mandelbrot"])
                .pick_file()
        {
            ui.close();
            self.open_project(path, true);
        }
        if let Some(path) = crate::project::recovery_path()
            && path.is_file()
            && ui
                .add(Mark::History.row("Recover previous version’s autosave"))
                .clicked()
        {
            ui.close();
            self.open_project(path, true);
        }
        ui.separator();
        egui::CollapsingHeader::new((Mark::Keys.icon(), "My saved presets"))
            .show(ui, |ui| self.preset_controls(ui));
        ui.separator();
        if ui.add(Mark::Info.row("About GenBrot…")).clicked() {
            self.about_open = true;
            ui.close();
        }
        ui.weak(concat!("GenBrot v", env!("CARGO_PKG_VERSION")));
        ui.small(format!(
            "Project format {} · reads formats 1 and 2",
            crate::project::VERSION
        ));
        if ui.add(Mark::Update.row("Check for updates…")).clicked() {
            self.updates.start(ui.ctx(), true);
            ui.close();
        }
        ui.checkbox(&mut self.appearance.check_updates, "Check on startup")
            .on_hover_text("Ask GitHub for new GenBrot releases when the app starts.");
        if ui
            .add(Mark::Download.row("View updates on GitHub…"))
            .on_hover_text("Open the latest release and downloads in your browser.")
            .clicked()
        {
            ui.ctx().open_url(egui::OpenUrl::new_tab(
                "https://github.com/cantwalkwontrun/GenBrot/releases/latest",
            ));
            ui.close();
        }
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
            && let Err(error) = request.make_draft_with_bars(self.pad_drafts)
        {
            self.video_status = error;
            return;
        }
        let snapshot = if job == VideoJob::Export {
            self.checkpoint_snapshot(&request)
        } else {
            None
        };
        self.run_video(context, job, request, snapshot, job != VideoJob::Estimate);
    }

    fn checkpoint_snapshot(&self, request: &VideoRequest) -> Option<Project> {
        request.options.checkpoints.then(|| {
            let mut snapshot = self.project_snapshot();
            snapshot.video = request.options.clone();
            snapshot.camera_start = Some(SavedView::from(&request.start));
            snapshot.camera_end = Some(SavedView::from(&request.end));
            snapshot.video_follow_live = false;
            snapshot
        })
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
        self.spawn_video(context, job, request, snapshot, checking, false);
    }
    fn spawn_video(
        &mut self,
        context: &egui::Context,
        job: VideoJob,
        request: VideoRequest,
        snapshot: Option<Project>,
        checking: bool,
        repair: bool,
    ) {
        if job != VideoJob::Estimate
            && let Err(error) = self.queue.handoff(&request, &snapshot)
        {
            self.video_status = error;
            self.queue.finish(&self.video_status);
            context.request_repaint();
            return;
        }
        let resumable = !checking && snapshot.is_some();
        let control = Arc::new(VideoControl::new());
        let worker_control = Arc::clone(&control);
        let context = context.clone();
        let (sender, receiver) = mpsc::channel();
        match std::thread::Builder::new()
            .name("mandelbrot-video".into())
            .spawn(move || {
                if checking {
                    let report = (|| {
                        let backup = if repair {
                            Some(video::repair_with_progress(
                                &request,
                                snapshot.as_ref().ok_or("Missing project")?,
                                &worker_control,
                                |done, total| {
                                    let _ = sender.send(VideoEvent::Repair(done, total));
                                    context.request_repaint();
                                },
                            )?)
                        } else {
                            None
                        };
                        let mut report = video::Preflight::check(&request, &worker_control)?;
                        if let Some(saved) = backup {
                            report
                                .cache
                                .push_str(&format!(" · Backup saved to {}", saved.display()));
                        }
                        Ok::<_, String>(report)
                    })();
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
            Err(error) => {
                self.queue.destination = None;
                self.video_status = format!("Could not start video worker: {error}");
                self.queue.finish(&self.video_status);
            }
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
                    VideoEvent::Repair(done, total) => {
                        self.video_progress = done as f32 / total.max(1) as f32;
                        self.video_status = if done == total {
                            "Rebuilding and checking resume project…".into()
                        } else {
                            format!(
                                "Backing up resume file · {:.1}% of {:.1} MiB",
                                self.video_progress * 100.,
                                total as f64 / 1048576.
                            )
                        };
                    }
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
                        self.queue.success = self.queue.checked() && result.is_ok();
                        if let Some(path) = active
                            .control
                            .recovered
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .take()
                        {
                            self.queue.recoveries.push(path);
                        }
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
            self.queue.destination = None;
            if self.checked.is_none() {
                self.queue.finish(&self.video_status);
            }
        }
    }

    fn preview_video_settings(&self) -> (Timing, [u32; 2], f64, bool, u32, usize, bool) {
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
            options.ping_pong,
        )
    }

    fn video_controls(&mut self, ui: &mut egui::Ui) {
        let previous_settings = self.preview_video_settings();
        let previous_colour_speed = self.video_options.colour_speed;
        let previous_blend = self.video_options.active_blend();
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
        self.reconcile_links();
        self.path_controls(ui);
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
        camera_changed |= ui.checkbox(&mut self.video_options.focal_path,"Follow zoom towards target")
            .on_hover_text("Pan more while the frame is wide. This avoids a sudden jump near a deep target. Turn off for the original straight interpolation.").changed();
        ui.label("Colour speed (cycles / second)");
        ui.add(
            egui::Slider::new(&mut self.video_options.colour_speed, -1.0..=1.0)
                .clamping(egui::SliderClamping::Edits)
                .step_by(0.005),
        )
        .on_hover_text("Palette cycles per second; negative values reverse the direction.");
        if ui.button("Open animation timeline").clicked() {
            self.timeline.open = true;
        }
        ui.add_space(6.0);
        ui.label("Forward duration (seconds)");
        let options = &mut self.video_options;
        let step = 1.0 / f64::from(options.fps);
        let duration_changed = ui
            .add(
                egui::Slider::new(&mut options.seconds, step..=f64::from(MAX_SECONDS))
                    .clamping(egui::SliderClamping::Edits)
                    .step_by(step)
                    .max_decimals(4),
            )
            .changed();
        ui.label("Frames per second");
        let fps_changed = ui
            .add(egui::Slider::new(&mut options.fps, 1..=MAX_FPS))
            .changed();
        if duration_changed || fps_changed {
            let frames = options.timing().frames();
            self.video_options
                .set_forward_frames(frames.max(self.active_minimum()));
        }
        self.repeat_controls(ui);
        if duration_changed
            || fps_changed
            || camera_changed
            || previous_settings != self.preview_video_settings()
            || previous_blend != self.video_options.active_blend()
        {
            self.fit_automation();
        }
        self.timeline.set_repeats(&self.video_options);
        self.camera_summary(ui);
        ui.label("Resolution");
        ui.horizontal_wrapped(|ui| {
            for (name, width, height) in [
                ("720p", 1280, 720),
                ("1080p", 1920, 1080),
                ("4K", 3840, 2160),
                ("8K", 7680, 4320),
            ] {
                let options = &mut self.video_options;
                if ui
                    .selectable_label((options.width, options.height) == (width, height), name)
                    .on_hover_text(format!("{width} × {height}"))
                    .clicked()
                {
                    (options.width, options.height) = (width, height);
                }
            }
        });
        ui.label("Width (pixels)");
        ui.add(
            egui::Slider::new(&mut self.video_options.width, 64..=video::MAX_WIDTH).step_by(2.0),
        );
        ui.label("Height (pixels)");
        ui.add(
            egui::Slider::new(&mut self.video_options.height, 64..=video::MAX_HEIGHT).step_by(2.0),
        );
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
        ui.small(format!("Up to 8 × 8 at 8K · {} MiB shared sample budget",fractal::SAMPLE_BYTES >> 20))
            .on_hover_text("Large frames render in strips. 8 × 8 calculates 64 samples per pixel. Colour buffers and FFmpeg use additional memory.");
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
                ui.selectable_value(
                    &mut self.video_options.encoder,
                    Encoder::Hevc,
                    Encoder::Hevc.name(),
                );
            });
        if self.video_options.encoder != Encoder::Software {
            ui.small("Preflight checks this resolution. Software H.264 requires your approval if hardware fails.");
        }
        ui.small(video::memory_estimate(&self.video_options));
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
                .join(format!("genbrot-{stamp}.mp4"))
                .to_string_lossy()
                .into_owned();
        }
        ui.label(
            RichText::new(format!(
                "{} frames · existing files are protected",
                self.video_options.output_frames()
            ))
            .size(11.0)
            .color(TEXT_DIM),
        );
        self.processor_controls(ui);
        self.precision_hint(ui, true);
        ui.checkbox(&mut self.video_options.checkpoints, "Save frame checkpoints")
            .on_hover_text("Keep rendered PNG frames beside the MP4 so you can pause and resume. Long clips can use substantial disk space.");
        self.inspection_buttons(ui);
        self.queue_controls(ui);
        if self.active_video.is_none() && self.checked.is_none() && !self.queue.tools_busy() {
            if ui.button("Resume original export…").on_hover_text("Choose resume.mandelbrot in the saved .mp4.frames folder. The current edit stays open.").clicked(){
                self.resume_original(ui.ctx());
            }
            self.export_summary(ui, false);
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
            if self.video_options.draft_needs_bars() {
                ui.checkbox(&mut self.pad_drafts,"Fit draft with black bars")
                    .on_hover_text("Keeps the full view within 854 × 480. Turn off for a larger draft without bars.");
            }
            self.export_summary(ui, true);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(self.formula.can_render(), egui::Button::new("Draft MP4"))
                    .on_hover_text(
                        "Drafts target 854 × 480, up to 15 FPS and one sample per pixel. Wide or tall drafts use black bars by default.",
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
                    self.queue.running = false;
                    active.control.cancel();
                    self.video_status = "Stopping…".into();
                }
            }
        }
        if self.timeline.preview {
            self.needs_render |= camera_changed
                || previous_blend != self.video_options.active_blend()
                || previous_settings != self.preview_video_settings();
            self.needs_colour |= previous_colour_speed != self.video_options.colour_speed;
        }
        if previous_settings.0 != self.video_timing() {
            self.timeline.retime(self.video_timing());
        }
    }

    fn precision_hint(&self, ui: &mut egui::Ui, export: bool) {
        let Ok(formula) = self.formula.active() else {
            return;
        };
        let mut rows = Vec::new();
        let mut line =
            |label: &str, view: &View, w, h, samples, iterations, formula: Option<&Formula>| {
                let mag = view.zoom - view.lens.0[0].hypot(view.lens.0[2]).log10();
                let limit = crate::gpu::zoom_limit(view, w, h, samples);
                let reason = if view.zoom > limit {
                    Some("precision")
                } else if iterations > crate::gpu::MAX_ITERATIONS {
                    Some("over 8,192 iterations")
                } else {
                    formula.and_then(|f| {
                        let spacing =
                            view.span() * view.lens.spacing() / (h.max(1) * samples.max(1)) as f64;
                        if f.loses_offset_at(view, spacing, f64::from(f32::EPSILON), iterations) {
                            Some("intermediate offset")
                        } else {
                            f.gpu_program().err()
                        }
                    })
                };
                let status = reason.map_or_else(
                    || format!("GPU to 10^{limit:.2}"),
                    |msg| format!("CPU · {msg} (limit 10^{limit:.2})"),
                );
                let estimate = if let Some(f) = formula
                    && f.loses_offset_at(
                        view,
                        view.span() * view.lens.spacing() / (h.max(1) * samples.max(1)) as f64,
                        f64::EPSILON,
                        iterations,
                    ) {
                    "Check precision · large intermediate offset".to_owned()
                } else if formula.is_some_and(Formula::spatially_constant) {
                    "CPU · uniform formula · double precision".into()
                } else if self.backend == Backend::Gpu {
                    status
                } else {
                    "CPU".into()
                };
                rows.push(format!("{label} · effective 10^{mag:.3}× · {estimate}"));
            };
        if export {
            let request = self.video_request(formula);
            for (name, position) in [
                ("Start", crate::timeline::Position::START),
                ("End", crate::timeline::Position::END),
            ] {
                let frame = request.frame_request(position);
                line(
                    name,
                    &frame.view,
                    frame.width,
                    frame.height,
                    frame.samples,
                    frame.max_iterations,
                    frame.formula.as_ref(),
                );
            }
        } else if self.timeline.preview {
            let req = self.video_request(formula);
            let frame = req.frame_request(
                req.options
                    .sample(self.timeline.output_frame(req.timing()))
                    .position,
            );
            line(
                "Playhead",
                &frame.view,
                frame.width,
                frame.height,
                frame.samples,
                frame.max_iterations,
                frame.formula.as_ref(),
            );
        } else if self.detail_size.1 > 0 {
            line(
                "Canvas",
                &self.view.clone().with_camera(&self.colours.camera),
                self.detail_size.0,
                self.detail_size.1,
                self.samples,
                self.iterations,
                formula.as_ref(),
            );
        }
        for row in rows {
            let warn = row.contains("Check precision")
                || row.contains("intermediate offset")
                || row.contains("needs stable")
                || row.contains("uniform formula");
            let response = if warn {
                ui.colored_label(ui.visuals().warn_fg_color, egui::RichText::new(row).small())
            } else {
                ui.small(row)
            };
            response.on_hover_text("Effective magnification combines the main zoom, lens and push. Estimated single-precision limit at this centre, resolution and sample count. Beyond it GenBrot uses the CPU. Device availability and animated formula values can change the actual processor.");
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
        self.benchmark_controls(ui);
    }

    fn preset_controls(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("Save your view, formula, colours and keyframes locally.")
                .size(11.0)
                .color(TEXT_DIM),
        );
        ui.checkbox(&mut self.include_move,"Include camera move").on_hover_text("Store captures, zoom path, repeats and loop settings. Camera effects and keys are always saved. Save project for full export settings.");
        if self.include_move {
            let v = &self.video_options;
            ui.small(format!(
                "{} plays · {} frames · {:.3} s total",
                v.repeat_count,
                v.output_frames(),
                v.output_seconds()
            ));
        }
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
                    ui.close();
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
                    ui.close();
                    self.confirm_change(Departure::DeletePreset(index));
                }
            });
        }
        if let Some(error) = &self.preset_error {
            ui.colored_label(Color32::LIGHT_RED, error);
        }
    }

    fn colour_controls(&mut self, ui: &mut egui::Ui) {
        self.palette_browser(ui);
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
            if let Some(delta) =
                navigation::drag_step(&handle, &mut self.navigation.coordinates[usize::from(real)])
                && delta.x != 0.
            {
                self.drag_coordinate(real, f64::from(delta.x));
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
                self.coordinate_conflict = false;
                self.apply_coordinate_inputs();
            }
            if ui.button("Use current").clicked() {
                self.sync_coordinates();
            }
        });
        if self.coordinate_dirty {
            ui.label(
                RichText::new(if self.coordinate_conflict {"Draft from a different or recovered view · Apply to move here, or Use current to discard."}else{"Unapplied edits · current view"})
                    .size(11.0)
                    .color(self.appearance.theme.accent()),
            );
        }
        if let Some(error) = &self.coordinate_error {
            ui.colored_label(Color32::LIGHT_RED, error);
        }
    }

    fn sidebar(&mut self, ui: &mut egui::Ui, right_visible: bool) {
        let compact = self.tabbed();
        if compact && self.sidebar_tab == 2 {
            self.inspector(ui);
            return;
        }
        if !compact || self.sidebar_tab == 1 {
            self.formula_controls(ui);
            self.gallery_button(ui);
            ui.separator();
        }
        if !compact || self.sidebar_tab == 0 {
            if compact {
                section(ui, "Precise coordinates");
                self.coordinate_controls(ui);
                ui.separator();
                if !right_visible {
                    self.processor_controls(ui);
                }
            }
            self.motion_controls(ui);
            self.camera_controls(ui);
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
        let (response, zoom) = navigation::rail(
            ui,
            self.view.zoom,
            0.0..=limit,
            self.zoom_drag_range.is_some(),
        );
        self.zoom_drag_range = (response.is_pointer_button_down_on()
            && !navigation::cancelled(ui.ctx())
            && (self.zoom_drag_range.is_some() || ui.input(|i| i.pointer.primary_pressed())))
        .then_some(limit);
        if zoom != self.view.zoom {
            self.view.zoom = zoom;
            self.reset_pan_sliders();
            self.needs_render = true;
        }
        ui.add_space(8.0);
        self.precision_hint(ui, false);
        ui.collapsing("Zoom settings", |ui| {
            self.motion_quality(ui);
            ui.label("Wheel and pinch sensitivity");
            ui.add(egui::Slider::new(&mut self.appearance.wheel_percent, 25..=300).suffix("%"));
            ui.label("Zoom smoothing");
            ui.add(egui::Slider::new(&mut self.appearance.smoothing_ms, 0..=100).suffix(" ms"))
                .on_hover_text("Higher values ease into the new view more gradually. Set to zero for immediate zoom.");
            if ui.button("Reset zoom settings").clicked() {
                let defaults = Appearance::default();
                self.appearance.wheel_percent = defaults.wheel_percent;
                self.appearance.smoothing_ms = defaults.smoothing_ms;
                if self.appearance.fast_motion { self.appearance.fast_motion = false; self.needs_render = true; self.rendering = false; }
            }
        });
        self.path_link_controls(ui);
        ui.add_enabled_ui(!self.timeline.preview,|ui|{
        self.pan_control(ui, true);
        self.pan_control(ui, false);
        ui.horizontal_wrapped(|ui| {
            let moved=self.pan_offsets()!=[0.,0.];
            if ui.add_enabled(moved,egui::Button::new("Centre pan")).on_hover_text("Return both axes to the exact pan centre.").clicked(){
                self.set_pan_offsets(0.,0.);
            }
            if ui.add_enabled(moved,egui::Button::new("Set centre here")).on_hover_text("Make the current position the midpoint of both sliders without moving the view.").clicked(){
                self.reset_pan_sliders();
            }
        });
        });
        if self.timeline.preview {
            if ui.button("Return to live to pan").clicked() {
                self.timeline.pause();
                self.timeline.preview = false;
                self.needs_render = true;
            }
        } else {
            ui.small(match (self.follow_path, self.linked_points) {
                (true, [true, true]) => "Pan · Live + A and B",
                (true, [true, false]) => "Pan · Live + A",
                (true, [false, true]) => "Pan · Live + B",
                _ => "Pan · Live centre",
            });
        }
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
        if !self.tabbed() {
            egui::CollapsingHeader::new("Precise coordinates")
                .show(ui, |ui| self.coordinate_controls(ui));
        }
    }

    fn inspector(&mut self, ui: &mut egui::Ui) {
        self.effects_controls(ui);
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
        ui.label("Preview resolution");
        let before = self.preview_width;
        ui.horizontal_wrapped(|ui| {
            for (label, width) in [("Canvas",None),("1080p",Some(1920)),("4K",Some(3840)),("8K",Some(7680))] {
                ui.selectable_value(&mut self.preview_width,width,label)
                .on_hover_text("Fixed previews use 16∶9 in Explore and keep the video aspect during playback. This setting lasts until you close GenBrot.");
            }
        });
        if before != self.preview_width {
            self.needs_render = true;
            self.stop_navigation();
        }
        if let Some(w) = self.preview_width {
            ui.small(format!("Up to {w} × {} · preview only", w * 9 / 16));
            if let Some(job) = &self.still.source
                && let Some(image) = &self.rendered
                && image.generation == job.request.generation
                && image.samples < job.request.samples
            {
                ui.small(format!(
                    "Preview uses {0}×{0} samples to fit memory. Export keeps your settings.",
                    image.samples
                ));
            }
        } else {
            ui.label(format!("Canvas scale · {:.0}%", self.quality * 100.));
            if ui.add(egui::Slider::new(&mut self.quality, 0.25..=2.0).step_by(0.05).show_value(false))
                .on_hover_text("100% uses the canvas pixel size. Higher settings render extra detail. Texture and sample limits can reduce the actual size shown below the image.")
                .changed() {
                self.needs_render = true;
            }
        }
        self.motion_quality(ui);
        ui.checkbox(&mut self.show_loupe, "1:1 canvas loupe")
            .on_hover_text(
                "Hover over the finished image to see original render pixels at display density.",
            );
        if !self.preview_info.is_empty() {
            ui.collapsing("Preview diagnostics", |ui| {
                ui.small(&self.preview_info);
                if let Some(frame) = &self.displayed {
                    ui.small(format!(
                        "Displayed {} × {}{}",
                        frame.size[0],
                        frame.size[1],
                        if frame.preview { " · refining" } else { "" }
                    ));
                }
            });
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

    fn preview_moving(&self) -> bool {
        self.timeline.is_moving()
            || self.navigation.moving()
            || self.zoom_drag_range.is_some()
            || self.pan_drag.is_some()
    }
    fn motion_quality(&mut self, ui: &mut egui::Ui) {
        let previous = (self.appearance.fast_motion, self.appearance.adaptive);
        ui.horizontal(|ui|{
            ui.label("Motion");
            ui.selectable_value(&mut self.appearance.fast_motion,false,"Sharp").on_hover_text("Render zoom and playback at the selected preview resolution and detail. Demanding views can update more slowly.");
            ui.selectable_value(&mut self.appearance.fast_motion,true,"Fast").on_hover_text("Temporarily reduce resolution while navigating and playing.");
        });
        if self.appearance.fast_motion {
            ui.checkbox(&mut self.appearance.adaptive, "Adaptive playback");
            if self.appearance.adaptive {
                ui.label("Target frames per second");
                ui.add(egui::Slider::new(&mut self.appearance.target_fps, 5..=60));
                ui.label("Minimum moving edge");
                ui.add(
                    egui::Slider::new(&mut self.appearance.floor, 128..=3840)
                        .step_by(32.)
                        .suffix(" px"),
                );
                ui.small("Up to 4K in motion, limited by the preview size. Full detail returns on pause.");
            }
        }
        if (self.appearance.fast_motion, self.appearance.adaptive) != previous {
            self.needs_render = true;
            self.rendering = false;
        }
    }
    fn canvas(&mut self, ui: &mut egui::Ui) {
        let available = ui.available_size();
        let sense = if self.timeline.preview || self.path_overlay.open {
            Sense::hover()
        } else {
            Sense::click_and_drag()
        };
        let (id, canvas) = ui.allocate_space(available);
        ui.painter()
            .rect_filled(canvas, 0.0, Color32::from_rgb(8, 9, 18));
        let target = if self.timeline.preview {
            egui::vec2(
                self.video_options.width as f32,
                self.video_options.height as f32,
            )
        } else if self.preview_width.is_some() {
            egui::vec2(16., 9.)
        } else {
            canvas.size()
        };
        if target.x <= 0. || target.y <= 0. || !canvas.is_positive() {
            return;
        }
        let scale = (canvas.width() / target.x).min(canvas.height() / target.y);
        let rect = egui::Rect::from_center_size(canvas.center(), target * scale);
        let response = ui.interact(rect, id, sense);
        let editing_path = self.path_overlay.open && !self.timeline.preview;
        if editing_path {
            self.stop_navigation();
        } else {
            self.navigate_canvas(&response, rect);
        }
        self.paint_canvas(ui, rect);
        let generation = self.generation.load(Ordering::Relaxed);
        let complete = self
            .displayed
            .as_ref()
            .is_some_and(|f| f.generation == generation && !f.preview);
        let mut tile_colours = self.colours.clone();
        tile_colours.phase = (tile_colours.phase + self.colour_motion).rem_euclid(1.);
        self.tiles.paint(
            ui,
            rect,
            generation,
            complete || !self.tiles_match_view(),
            &tile_colours,
            self.library.vision,
        );
        if editing_path {
            self.paint_path(ui, rect);
        }
        if !editing_path
            && self.show_loupe
            && complete
            && let Some(frame) = &self.displayed
            && let Some(p) = response.hover_pos()
        {
            let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
            self.loupe.show(
                ui,
                frame,
                egui::emath::RectTransform::from_to(rect, uv) * p,
                rect,
                uv,
            );
        }
        if self.library.vision != library::Vision::Normal {
            let tag = egui::Rect::from_min_size(
                rect.left_top() + egui::vec2(6., 6.),
                egui::vec2(176., 24.),
            );
            ui.painter()
                .rect_filled(tag, 4., Color32::from_black_alpha(205));
            ui.painter().text(
                tag.center(),
                egui::Align2::CENTER_CENTER,
                format!("Preview · {}", self.library.vision.label()),
                egui::FontId::proportional(13.),
                Color32::WHITE,
            );
        }
        let pixels_per_point = ui.ctx().pixels_per_point();
        let requested = if let Some(w) = self.preview_width {
            let size = egui::vec2(w as f32, (w * 9 / 16) as f32);
            target * (size.x / target.x).min(size.y / target.y)
        } else {
            rect.size() * pixels_per_point * self.quality
        };
        let (width, height) = (requested.x.max(1.), requested.y.max(1.));
        let moving = self.preview_moving();
        let reduced = moving && self.appearance.fast_motion;
        let edge = if !reduced {
            7680
        } else if self.appearance.adaptive {
            self.performance.adaptive_edge.max(self.appearance.floor)
        } else if self.navigation.moving() {
            if self.formula.enabled {
                384
            } else if self.view.zoom >= 9. {
                144
            } else {
                960
            }
        } else {
            640
        };
        let samples = if reduced {
            1
        } else if self.timeline.preview && !self.video_follow_live {
            self.video_options.samples
        } else {
            self.samples
        };
        let side = ui.ctx().input(|i| i.max_texture_side).min(edge);
        let blend = self.timeline.preview
            && self
                .video_options
                .blend_weight(self.video_timing().frame(self.timeline.position))
                > 0.;
        let (size, samples) = if self.preview_width.is_some() {
            let size = still::preview_size(width, height, side, 1, blend);
            (size, still::fitting_samples(size.0, size.1, samples, blend))
        } else {
            (
                still::preview_size(width, height, side, samples, blend),
                samples,
            )
        };
        self.preview_info = still::diagnostics(
            [width, height],
            size,
            side,
            samples,
            blend,
            reduced,
            if self.timeline.preview {
                self.video_options.width as f32 / self.video_options.height as f32
            } else {
                rect.width() / rect.height().max(1.)
            },
        );
        if !moving {
            self.detail_size = size;
        }
        let canvas_size = if let Some(w) = self.preview_width {
            [w, w * 9 / 16]
        } else {
            [rect.width(), rect.height()].map(|v| (v * pixels_per_point).round().max(1.) as usize)
        };
        let resized = !self.timeline.preview && self.canvas_size != Some(canvas_size);
        let mode_changed = moving != self.fast_preview
            || self.timeline.preview != self.requested_timeline_time.is_some();
        // In sharp mode let both workers finish a frame before taking the
        // latest pointer or playhead position. Otherwise fast input can cancel
        // every full-resolution image before it reaches the display.
        let pending_colour = !self.appearance.fast_motion
            && self.colour_worker.busy
            && self.rendered.as_ref().is_some_and(|r| {
                self.displayed
                    .as_ref()
                    .is_none_or(|f| f.generation != r.generation)
            });
        if (self.needs_render || size != self.render_size || mode_changed || resized)
            && (!moving || (!self.rendering && !pending_colour) || mode_changed)
            && self.formula.can_render()
        {
            self.canvas_size = Some(canvas_size);
            self.schedule(size.0, size.1);
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if navigation::cancelled(&ctx)
            || !ctx.input(|i| i.pointer.primary_down() || i.pointer.primary_released())
        {
            self.zoom_drag_range = None;
            self.pan_drag = None;
        }
        self.receive();
        self.receive_benchmark(&ctx);
        self.receive_video();
        self.advance_queue(&ctx);
        let timing = self.video_timing();
        self.timeline.set_repeats(&self.video_options);
        self.timeline.play_blocked = !self.formula.can_render();
        if self.timeline.play_blocked {
            self.timeline.pause();
        }
        // Resolve a press against the frame that was actually painted.
        if !ctx.input(|i| i.pointer.any_pressed()) {
            self.needs_render |= self.timeline.advance(&ctx, timing);
        }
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
        self.updates.poll();
        let prior = self.history_snapshot();
        self.history.skip = false;
        if ctx.input(|i| i.key_pressed(egui::Key::Escape))
            && self.prompt.is_none()
            && !self.updates.open
            && !ctx.text_edit_focused()
            && let Some(project) = self.history.cancel()
        {
            ctx.stop_dragging();
            self.stop_navigation();
            self.path_overlay.cancel();
            if let Err(e) = self.apply_project(project) {
                self.project_files.status = e;
            }
        }
        if !self.updates.open && self.prompt.is_none() && self.checked.is_none() {
            self.history_shortcuts(&ctx);
            if !ctx.text_edit_focused()
                && self.mapping.is_none()
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::E))
            {
                self.colours.effects.enabled = !self.colours.effects.enabled;
                self.needs_colour = true;
            }
        }
        self.backdrop(ui);
        self.toolbar(ui);
        self.receive_png(&ctx);
        self.messages(ui);
        if !self.updates.open
            && self.prompt.is_none()
            && self.checked.is_none()
            && self.mapping.is_none()
        {
            self.key_undo_notice(&ctx);
        }
        let full_timeline = !self.tabbed() || ui.available_width() < 1110.;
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
        if self.prompt.is_some() {
            self.show_prompt(&ctx);
        } else {
            self.show_recovery(&ctx);
            self.show_mapping(&ctx);
            self.show_check(&ctx);
            self.show_inspector(&ctx);
            if self.about_open {
                self.show_about(&ctx);
            } else if self.checked.is_none()
                && self.mapping.is_none()
                && self.recovery_browser.is_none()
            {
                self.show_updates(&ctx);
            }
        }
        let mut project = self.history_snapshot();
        let navigating = self.navigation.moving();
        self.reconcile_links();
        self.history.observe(
            prior,
            &project,
            navigating || ctx.input(|i| i.focused && i.pointer.any_down()),
        );
        if self.project_files.recovery.is_some() {
            project.pan_centre = None;
            project.pan_links = None;
            self.project_files
                .observe(project, self.timeline.is_moving() || navigating, &ctx);
        }
        if self.rendering {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn set_minimized(&mut self, minimized: bool) {
        if minimized && !self.was_minimized {
            self.stop_navigation();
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
        self.queue.shutdown();
        self.gallery.stop();
        self.still.cancel();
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
        #[cfg(windows)]
        if let Some(tray) = &self.tray
            && tray.take_about()
        {
            self.about_open = true;
        }
        self.receive_video();
        self.handle_close(ctx);
        self.advance_queue(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }
}

fn section(ui: &mut egui::Ui, name: &str) {
    ui.add_space(5.);
    ui.label(RichText::new(name).heading().strong());
    ui.add_space(4.);
}

#[cfg(test)]
fn headless(
    ctx: &egui::Context,
    input: egui::RawInput,
    draw: impl FnMut(&mut egui::Ui),
) -> egui::FullOutput {
    let mut output = ctx.run_ui(input, draw);
    // A headless pass has no renderer to consume the texture updates.
    output.textures_delta.clear();
    output
}

#[cfg(test)]
fn configure_style(ctx: &egui::Context) {
    appearance::install_fonts(ctx);
    appearance::Theme::default().apply(ctx);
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
        let initial = headless(&context, input(vec![]), |ui| studio.draw(ui));
        assert!(!initial.shapes.is_empty());
        assert!(studio.render_size.0 > 100 && studio.render_size.1 > 100);
        let generation = studio.generation.load(Ordering::Relaxed);
        let pointer = egui::pos2(700.0, 350.0);
        let _ = headless(
            &context,
            input(vec![egui::Event::PointerMoved(pointer)]),
            |ui| studio.draw(ui),
        );
        let _ = headless(
            &context,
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
        studio.pan_by(0.5, -0.25);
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
        let _ = headless(&context, input(vec![]), |ui| {
            rect = studio.coordinate_row(ui, true).rect;
        });
        let start = rect.center();
        let moved = start + egui::vec2(24.0, 0.0);
        let _ = headless(
            &context,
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
        let _ = headless(
            &context,
            input(vec![egui::Event::PointerMoved(moved)]),
            |ui| {
                let _ = studio.coordinate_row(ui, true);
            },
        );
        let _ = headless(
            &context,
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
        let layout = headless(&context, input(vec![]), |ui| draw(&mut studio, ui));
        let (before, _) = studio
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
            let _ = headless(
                &context,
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
        let (after, _) = studio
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
        studio.colours.camera.animate = true;
        studio.colours.camera.recorded = true;
        studio.colours.camera.keys = vec![
            (Position::START, [12., 3., 0.89]),
            (Position::END, [87., 23., 1.4]),
        ];
        studio.colours.effects.enabled = true;
        studio.colours.effects.recorded = true;
        studio.colours.effects.keys =
            vec![(Position::START, [0.2; 16]), (Position::END, [0.8; 16])];
        studio.video_options.fps = 9;
        studio.video_options.seconds = 1.0;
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

        let output = headless(&context, input(vec![]), |ui| studio.draw(ui));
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
            let _ = headless(
                &context,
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
                let (image, _) = studio.receiver.recv_timeout(remaining).unwrap();
                if image.generation == generation && !image.preview {
                    break Arc::new(image);
                }
            }
        };
        let video = studio.video_request(studio.formula.active().unwrap());
        let (view, formula) = video.geometry_at(at);
        let expected = RenderRequest {
            camera_aspect: Some(video.options.width as f64 / video.options.height as f64),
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
        studio.rendered_timeline_time = studio.requested_timeline_time;
        assert_eq!(studio.image_colours(), video.frame_colours(at));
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
        studio.video_options.seconds = 2.0;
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
        let remaining: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(remaining, vec![folder.clone()]);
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
        let result = headless(&context, input(vec![]), |ui| studio.video_controls(ui));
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
