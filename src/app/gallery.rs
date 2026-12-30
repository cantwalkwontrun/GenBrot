use super::icons::Icon;
use crate::formula::FormulaSettings;
use crate::fractal::{self, Backend, ColourSettings, RenderRequest, View};
use eframe::egui::{self, Rect, Sense, Stroke, StrokeKind, vec2};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc,
};

const COUNT: usize = 6;
const ROWS: usize = 3;
const VISIBLE_COLUMNS: usize = 2;
const WIDTH: usize = 208;
const HEIGHT: usize = 117;
const CAPTION: f32 = 20.;
const GAP: f32 = 10.;
const GALLERY_WIDTH: f32 = WIDTH as f32 * VISIBLE_COLUMNS as f32 + GAP;
const GALLERY_HEIGHT: f32 = (HEIGHT as f32 + CAPTION) * ROWS as f32 + 2. * GAP + 94.;

#[derive(Clone)]
pub(super) struct Scene {
    pub timing: crate::timeline::Timing,
    pub formula: FormulaSettings,
    pub view: View,
    pub colours: ColourSettings,
}

#[derive(Clone)]
pub(super) struct Choice {
    pub scene: Scene,
    pub seed: u32,
    pub number: usize,
    pub strength: f64,
}

impl Choice {
    pub fn name(&self) -> String {
        format!(
            "Variation {} · {:.0}% · {}",
            self.seed,
            self.strength * 100.0,
            self.number
        )
    }
}

pub(super) enum GalleryAction {
    Use(Choice),
    Save(Choice),
}

struct Tile {
    choice: Choice,
    thumbnail: egui::TextureHandle,
    pinned: bool,
}

impl Tile {
    fn show(&mut self, ui: &mut egui::Ui, rect: Rect) -> Option<GalleryAction> {
        let id = egui::Id::unique(("variation", self.thumbnail.id()));
        let name = self.choice.name();
        let image = Rect::from_min_size(rect.min, vec2(WIDTH as f32, HEIGHT as f32));
        let pin_rect = Rect::from_min_size(image.left_top() + vec2(5., 5.), vec2(27., 27.));
        let save_rect = Rect::from_min_size(image.right_top() + vec2(-32., 5.), vec2(27., 27.));
        let response = ui
            .interact(rect, id, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), format!("Apply {name}"))
        });
        let painter = ui.painter();
        let accent = ui.visuals().hyperlink_color;
        painter.image(
            self.thumbnail.id(),
            image,
            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
            egui::Color32::WHITE,
        );
        if response.hovered() || response.has_focus() || self.pinned {
            painter.rect_stroke(image, 2., Stroke::new(1.5, accent), StrokeKind::Inside);
        }
        painter.text(
            image.left_bottom() + vec2(0., CAPTION / 2. + 1.),
            egui::Align2::LEFT_CENTER,
            &name,
            egui::TextStyle::Small.resolve(ui.style()),
            ui.visuals().text_color(),
        );
        let pin = Icon::Pin(self.pinned).button(ui, pin_rect, id.with("pin"));
        let save = Icon::Save.button(ui, save_rect, id.with("save"));
        if pin.clicked() {
            self.pinned = !self.pinned;
            ui.ctx().request_repaint();
        } else if save.clicked() {
            return Some(GalleryAction::Save(self.choice.clone()));
        } else if response.clicked() {
            return Some(GalleryAction::Use(self.choice.clone()));
        }
        if !pin.hovered() && !save.hovered() {
            response.on_hover_ui(|ui| {
                ui.strong("Click to apply");
                for p in &self.choice.scene.formula.parameters {
                    ui.label(format!("{} = {:.5}", p.name, p.value));
                }
            });
        }
        None
    }
}

enum ResultItem {
    Tile(Box<Choice>, egui::ColorImage),
    Finished(Result<(), String>),
}

pub(super) struct Gallery {
    pub open: bool,
    pub status: String,
    pub action_status: String,
    seed: u32,
    strength: f64,
    base: Option<Scene>,
    tiles: Vec<Tile>,
    first_column: usize,
    current: Arc<AtomicU64>,
    receiver: Option<mpsc::Receiver<ResultItem>>,
}

impl Default for Gallery {
    fn default() -> Self {
        Self {
            open: false,
            status: String::new(),
            action_status: String::new(),
            seed: 1234,
            strength: 0.20,
            base: None,
            tiles: Vec::new(),
            first_column: 0,
            current: Arc::new(AtomicU64::new(0)),
            receiver: None,
        }
    }
}

impl Gallery {
    pub fn reopen(&mut self) -> bool {
        self.open = self.base.is_some();
        self.open
    }

    pub fn start(&mut self, ctx: &egui::Context, base: Scene, backend: Backend) {
        self.base = Some(base);
        self.open = true;
        self.generate(ctx, backend);
    }

    fn begin_generation(&mut self) -> u64 {
        // Discard queued results even if the replacement worker fails to start.
        self.receiver = None;
        self.action_status.clear();
        self.tiles.retain(|tile| tile.pinned);
        self.first_column = 0;
        self.current.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn generate(&mut self, ctx: &egui::Context, backend: Backend) {
        let Some(base) = self.base.clone() else {
            return;
        };
        let generation = self.begin_generation();
        let current = Arc::clone(&self.current);
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        let seed = self.seed;
        let strength = self.strength;
        let thread = std::thread::Builder::new()
            .name("fractal-variations".into())
            .spawn(move || {
                let result = (|| -> Result<(), String> {
                    let choices = choices(base, seed, strength)?;
                    for choice in choices {
                        if current.load(Ordering::Relaxed) != generation {
                            return Ok(());
                        }
                        let mut formula = choice.scene.formula.clone();
                        let program = formula.compile()?;
                        let job = RenderRequest {
                            camera_aspect: None,
                            generation,
                            view: choice
                                .scene
                                .view
                                .clone()
                                .with_camera(&choice.scene.colours.camera),
                            formula: Some(formula.snapshot(&program)),
                            width: WIDTH,
                            height: HEIGHT,
                            max_iterations: 240,
                            samples: 1,
                        };
                        job.check_precision()?;
                        let Some(frame) = fractal::render_on(backend, &job, &current, true) else {
                            return Ok(());
                        };
                        let rgba = fractal::colourise(&frame, &choice.scene.colours);
                        let image =
                            egui::ColorImage::from_rgba_unmultiplied([WIDTH, HEIGHT], &rgba);
                        if sender
                            .send(ResultItem::Tile(Box::new(choice), image))
                            .is_err()
                        {
                            return Ok(());
                        }
                        ctx.request_repaint();
                    }
                    Ok(())
                })();
                let _ = sender.send(ResultItem::Finished(result));
                ctx.request_repaint();
            });
        match thread {
            Ok(_) => {
                self.receiver = Some(receiver);
                self.status = "Rendering variations…".into();
            }
            Err(error) => self.status = format!("Could not start the gallery: {error}"),
        }
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        backend: Backend,
        live: impl FnOnce() -> Result<Scene, String>,
    ) -> Option<GalleryAction> {
        if !self.open {
            return None;
        }
        if let Some(receiver) = &self.receiver {
            loop {
                match receiver.try_recv() {
                    Ok(ResultItem::Tile(choice, image)) => {
                        let thumbnail =
                            ctx.load_texture(choice.name(), image, egui::TextureOptions::LINEAR);
                        self.tiles.push(Tile {
                            choice: *choice,
                            thumbnail,
                            pinned: false,
                        });
                    }
                    Ok(ResultItem::Finished(result)) => {
                        self.status = result.err().unwrap_or_default();
                        self.receiver = None;
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.receiver = None;
                        self.status = "The variation worker stopped.".into();
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
        }

        let mut open = self.open;
        let mut action = None;
        // Window sizes include the title bar and margins. Reserve the same
        // space before the first thumbnail is ready as after the last arrives.
        let frame = egui::Frame::window(&ctx.global_style());
        let size = vec2(GALLERY_WIDTH, GALLERY_HEIGHT + 36.) + frame.total_margin().sum();
        egui::Window::new("Variation gallery")
            .open(&mut open)
            .frame(frame)
            .default_pos(ctx.content_rect().center() - size * 0.5)
            .fixed_size(size)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut self.seed).prefix("Seed "));
                    ui.spacing_mut().slider_width = 138.;
                    ui.add(
                        egui::Slider::new(&mut self.strength, 0.01..=1.0)
                            .step_by(0.01)
                            .text("Strength"),
                    );
                });
                ui.horizontal(|ui| {
                    let generate = ui.button("Generate").clicked();
                    if generate && self.base.is_some() {
                        self.generate(ctx, backend);
                    }
                    if ui.button("Use live formula as base").clicked()
                        || (generate && self.base.is_none())
                    {
                        match live() {
                            Ok(scene) => self.start(ctx, scene, backend),
                            Err(error) => self.status = error,
                        }
                    }
                    let columns = self.tiles.len().div_ceil(ROWS);
                    let last = columns.saturating_sub(VISIBLE_COLUMNS);
                    self.first_column = self.first_column.min(last);
                    if last > 0 {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(self.first_column < last, egui::Button::new("→"))
                                .on_hover_text("Next column")
                                .clicked()
                            {
                                self.first_column += 1;
                            }
                            ui.small(format!(
                                "{}–{} / {columns}",
                                self.first_column + 1,
                                self.first_column + VISIBLE_COLUMNS
                            ));
                            if ui
                                .add_enabled(self.first_column > 0, egui::Button::new("←"))
                                .on_hover_text("Previous column")
                                .clicked()
                            {
                                self.first_column -= 1;
                            }
                        });
                    }
                });
                let combined = [self.action_status.as_str(), self.status.as_str()]
                    .into_iter()
                    .filter(|m| !m.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                let hint = if combined.is_empty() {
                    "Click a variation to apply it. Pin to keep it or save it as a preset."
                } else {
                    &combined
                };
                ui.add(egui::Label::new(egui::RichText::new(hint).small()).truncate())
                    .on_hover_text(hint);
                ui.add_space(3.);
                action = self.grid(ui);
            });
        self.open = open;
        if !open {
            self.stop();
        }
        action
    }

    fn grid(&mut self, ui: &mut egui::Ui) -> Option<GalleryAction> {
        // Fill down each column so existing targets stay put while thumbnails arrive.
        let cell = vec2(WIDTH as f32, HEIGHT as f32 + CAPTION);
        let (_, grid) = ui.allocate_space(vec2(GALLERY_WIDTH, cell.y * ROWS as f32 + 2. * GAP));
        let mut result = None;
        for slot in 0..ROWS * VISIBLE_COLUMNS {
            let origin = grid.min
                + vec2(
                    (slot / ROWS) as f32 * (cell.x + GAP),
                    (slot % ROWS) as f32 * (cell.y + GAP),
                );
            let rect = Rect::from_min_size(origin, cell);
            if let Some(tile) = self.tiles.get_mut(self.first_column * ROWS + slot) {
                if let Some(action) = tile.show(ui, rect) {
                    result = Some(action);
                }
            } else if self.receiver.is_some() {
                ui.painter().rect_filled(
                    Rect::from_min_size(origin, vec2(cell.x, HEIGHT as f32)),
                    4.,
                    ui.visuals().extreme_bg_color,
                );
            }
        }
        result
    }

    pub fn stop(&mut self) {
        if self.receiver.take().is_some() {
            self.status = "Generation stopped. Choose Generate to restart.".into();
            self.current.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn choices(mut base: Scene, seed: u32, strength: f64) -> Result<Vec<Choice>, String> {
    base.formula.compile()?;
    if base.formula.parameters.is_empty() {
        base.formula.recurrence = format!(
            "({}) + complex(offset_re, offset_im)",
            base.formula.recurrence
        );
        base.formula.compile()?;
        for parameter in &mut base.formula.parameters {
            parameter.min = -0.5;
            parameter.max = 0.5;
        }
    }
    let mut random = u64::from(seed);
    Ok((1..=COUNT)
        .map(|number| {
            let mut scene = base.clone();
            for parameter in &mut scene.formula.parameters {
                let amount = random_unit(&mut random) - 0.5;
                parameter.value = (parameter.value
                    + (parameter.max - parameter.min) * strength * amount)
                    .clamp(parameter.min, parameter.max);
            }
            Choice {
                scene,
                seed,
                number,
                strength,
            }
        })
        .collect())
}

pub(super) fn random_unit(state: &mut u64) -> f64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut mixed = *state;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    let bits = (mixed ^ (mixed >> 31)) >> 11;
    bits as f64 / (1_u64 << 53) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click(pos: egui::Pos2) -> Vec<egui::Event> {
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        vec![egui::Event::PointerMoved(pos), press(true), press(false)]
    }

    #[test]
    fn restarting_discards_queued_results_before_worker_launch() {
        let (tx, rx) = mpsc::channel();
        tx.send(ResultItem::Finished(Ok(()))).unwrap();
        let mut gallery = Gallery {
            receiver: Some(rx),
            ..Default::default()
        };
        let previous = gallery.current.load(Ordering::Relaxed);
        assert_ne!(gallery.begin_generation(), previous);
        assert!(gallery.receiver.is_none());
        assert!(tx.send(ResultItem::Finished(Ok(()))).is_err());
    }

    #[test]
    fn completing_generation_keeps_action_errors() {
        let ctx = egui::Context::default();
        let (tx, rx) = mpsc::channel();
        tx.send(ResultItem::Finished(Ok(()))).unwrap();
        let mut gallery = Gallery {
            open: true,
            receiver: Some(rx),
            action_status: "Preset could not be saved".into(),
            ..Default::default()
        };
        crate::app::headless(&ctx, Default::default(), |_| {
            gallery.show(&ctx, Backend::Cpu, || Err("Invalid formula".into()));
        });
        assert!(gallery.receiver.is_none());
        assert_eq!(gallery.action_status, "Preset could not be saved");
    }

    #[test]
    fn gallery_uses_three_rows_and_routes_clicks_independently() {
        let ctx = egui::Context::default();
        crate::app::configure_style(&ctx);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(850., 600.));
        let scene = Scene {
            timing: crate::timeline::Timing {
                fps: 30,
                seconds: 5.,
            },
            formula: crate::formula::JULIA.settings(),
            view: View::default(),
            colours: ColourSettings::default(),
        };
        let mut gallery = Gallery {
            open: true,
            ..Default::default()
        };
        let mut ids = Vec::new();
        for choice in choices(scene.clone(), u32::MAX, 0.2)
            .unwrap()
            .into_iter()
            .chain(choices(scene, 42, 0.3).unwrap())
        {
            let thumbnail = ctx.load_texture(
                choice.name(),
                egui::ColorImage::filled([WIDTH, HEIGHT], egui::Color32::BLACK),
                egui::TextureOptions::LINEAR,
            );
            ids.push(egui::Id::unique(("variation", thumbnail.id())));
            gallery.tiles.push(Tile {
                choice,
                thumbnail,
                pinned: false,
            });
        }
        let draw = |gallery: &mut Gallery, events| {
            let mut result = None;
            let output = crate::app::headless(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |_| {
                    let action = gallery.show(&ctx, Backend::Cpu, || unreachable!());
                    if action.is_some() {
                        result = action;
                    }
                },
            );
            (result, output)
        };
        draw(&mut gallery, vec![]);
        draw(&mut gallery, vec![]);
        let (_, out) = draw(&mut gallery, vec![]);
        let rect = |i: usize| ctx.read_response(ids[i]).unwrap().rect;
        let first = rect(0);
        assert_eq!(first.top(), rect(3).top());
        assert!(first.right() < rect(3).left());
        assert!(first.bottom() < rect(1).top() && rect(1).bottom() < rect(2).top());
        for &id in &ids[..6] {
            let tile = ctx.read_response(id).unwrap();
            assert!(
                screen.contains_rect(tile.rect) && tile.interact_rect.contains_rect(tile.rect),
                "{:?} clipped to {:?}",
                tile.rect,
                tile.interact_rect
            );
        }
        let mut next = None;
        for shape in out.shapes {
            if let egui::Shape::Text(text) = shape.shape {
                assert!(!matches!(
                    text.galley.job.text.as_str(),
                    "Pin" | "Use" | "Save preset"
                ));
                if text.galley.job.text == "→" {
                    next = Some(text.galley.rect.translate(text.pos.to_vec2()).center())
                }
            }
        }
        let pin = ctx.read_response(ids[0].with("pin")).unwrap().rect;
        let save = ctx.read_response(ids[0].with("save")).unwrap().rect;
        assert!(pin.is_positive() && pin.width() == pin.height() && save.width() == save.height());
        assert!(first.contains_rect(pin) && first.contains_rect(save) && pin.right() < save.left());
        assert!(draw(&mut gallery, click(pin.center())).0.is_none());
        assert!(gallery.tiles[0].pinned);
        assert!(
            matches!(draw(&mut gallery,click(save.center())).0,Some(GalleryAction::Save(choice)) if choice.number==1)
        );
        assert!(gallery.tiles[0].pinned);
        assert!(
            matches!(draw(&mut gallery,click(first.center())).0,Some(GalleryAction::Use(choice)) if choice.number==1)
        );
        assert!(draw(&mut gallery, click(pin.center())).0.is_none());
        assert!(!gallery.tiles[0].pinned);
        gallery.status = "Long error message ".repeat(100);
        draw(&mut gallery, vec![]);
        assert_eq!(rect(0), first);
        draw(&mut gallery, click(next.unwrap()));
        assert_eq!(gallery.first_column, 1);
        draw(&mut gallery, vec![]);
        assert_eq!(rect(3), first);
        assert!(
            matches!(draw(&mut gallery,click(rect(6).center())).0,Some(GalleryAction::Use(choice)) if choice.seed==42)
        );
    }
    #[test]
    fn seed_reproduces_parameters_and_new_seed_changes_them() {
        let base = Scene {
            timing: crate::timeline::Timing {
                fps: 30,
                seconds: 5.,
            },
            formula: crate::formula::JULIA.settings(),
            view: View::default(),
            colours: ColourSettings::default(),
        };
        let values = |seed| {
            choices(base.clone(), seed, 0.15)
                .unwrap()
                .into_iter()
                .flat_map(|choice| choice.scene.formula.parameters.into_iter().map(|p| p.value))
                .collect::<Vec<_>>()
        };
        assert_eq!(values(42), values(42));
        assert_ne!(values(42), values(43));
    }
}

#[cfg(test)]
mod preview5_gallery {
    use super::*;
    use crate::app::Studio;

    #[test]
    fn gallery_keeps_the_compatible_capture_when_only_one_is_too_deep() {
        for deep_start in [true, false] {
            let mut s = Studio::with_context(&egui::Context::default());
            let tile = choices(s.gallery_scene().unwrap(), 1, 0.2)
                .unwrap()
                .remove(0);
            s.video_start = Some(View {
                zoom: if deep_start { 113. } else { 3. },
                ..View::default()
            });
            s.video_end = Some(View {
                zoom: if deep_start { 3. } else { 113. },
                ..View::default()
            });
            s.colours.camera.axes[0] = 54.;
            s.apply_gallery_choice(tile);
            assert_eq!(s.colours.camera.axes[0], 54.);
            assert!(
                s.video_request(s.formula.active().unwrap())
                    .camera_within_formula_limit()
            );
            assert_eq!(
                s.video_start.as_ref().map(|v| v.zoom),
                (!deep_start).then_some(3.)
            );
            assert_eq!(
                s.video_end.as_ref().map(|v| v.zoom),
                deep_start.then_some(3.)
            );
        }
    }

    #[test]
    fn saved_pinned_variation_keeps_original_animated_camera_timing() {
        let mut s = Studio::with_context(&egui::Context::default());
        let d = tempfile::tempdir().unwrap();
        s.preset_store = Some(d.path().join("audit.json"));
        s.colours.camera.animate = true;
        s.video_options.fps = 30;
        s.video_options.seconds = 5.;
        let tile = choices(s.gallery_scene().unwrap(), 1, 0.2)
            .unwrap()
            .remove(0);
        s.colours.camera.animate = false;
        s.video_options.fps = 60;
        s.video_options.seconds = 12.;
        s.save_gallery_choice(tile);
        let p = s.user_presets.last().unwrap();
        assert!(p.colours.camera.animate);
        let t = p.timeline.as_ref().unwrap();
        assert_eq!((t.fps, t.seconds), (30, 5.));
    }
}
