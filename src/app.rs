mod appearance;
#[cfg(all(test, not(debug_assertions)))]
mod benchmark_8k;
mod cinema_controls;
mod colour_worker;
mod coordinates;
mod dialogue;
mod formula_controls;
mod panels;
mod png_export;
mod preset_controls;
mod preview;
mod project_menu;
mod project_session;
mod video_controls;
mod video_jobs;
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

    fn project_modal_open(&self) -> bool {
        self.prompt.is_some() || self.updates.open || self.about_open
    }

    fn handle_project_shortcuts(&mut self, ctx: &egui::Context) {
        self.history.skip = false;
        if ctx.input(|i| i.key_pressed(egui::Key::Escape))
            && !self.project_modal_open()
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
        if !self.project_modal_open() && self.checked.is_none() {
            self.history_shortcuts(ctx);
            if !ctx.text_edit_focused()
                && self.mapping.is_none()
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::E))
            {
                self.colours.effects.enabled = !self.colours.effects.enabled;
                self.needs_colour = true;
            }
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
        self.handle_project_shortcuts(&ctx);
        self.backdrop(ui);
        self.toolbar(ui);
        self.receive_png(&ctx);
        self.messages(ui);
        if !self.project_modal_open() && self.checked.is_none() && self.mapping.is_none() {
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
        if self.rendering || self.colour_worker.busy {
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

    #[test]
    fn about_blocks_effect_shortcut() {
        let ctx = egui::Context::default();
        let mut studio = Studio::with_context(&ctx);
        let before = studio.colours.effects.enabled;
        for open in [true, false] {
            studio.about_open = open;
            let raw = input(vec![egui::Event::Key {
                key: egui::Key::E,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }]);

            let _ = headless(&ctx, raw, |_| studio.handle_project_shortcuts(&ctx));
            assert_eq!(
                studio.colours.effects.enabled,
                if open { before } else { !before }
            );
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
