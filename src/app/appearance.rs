use super::{Studio, TEXT_DIM};
use eframe::egui::{self, Color32, RichText, Stroke, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;
use std::path::PathBuf;

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Theme {
    #[default]
    GoldenOrbit,
    TidalBloom,
}

impl Theme {
    fn name(self) -> &'static str {
        match self {
            Self::GoldenOrbit => "Golden Orbit",
            Self::TidalBloom => "Tidal Bloom",
        }
    }
    pub fn accent(self) -> Color32 {
        match self {
            Self::GoldenOrbit => Color32::from_rgb(242, 202, 146),
            Self::TidalBloom => Color32::from_rgb(116, 224, 218),
        }
    }
    fn base(self) -> Color32 {
        match self {
            Self::GoldenOrbit => Color32::from_rgb(12, 14, 25),
            Self::TidalBloom => Color32::from_rgb(6, 18, 26),
        }
    }
    fn surface(self) -> Color32 {
        match self {
            Self::GoldenOrbit => Color32::from_rgb(25, 26, 42),
            Self::TidalBloom => Color32::from_rgb(14, 36, 46),
        }
    }

    pub fn apply(self, ctx: &egui::Context) {
        let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
        let accent = self.accent();
        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = self.base();
        v.window_fill = self.surface();
        v.extreme_bg_color = self.base();
        v.selection.bg_fill = accent.gamma_multiply(0.47);
        v.selection.stroke = Stroke::new(1.5, accent);
        v.hyperlink_color = accent;
        v.slider_trailing_fill = true;
        v.handle_shape = egui::style::HandleShape::Circle;
        v.override_text_color = Some(Color32::from_rgb(232, 234, 243));
        v.widgets.noninteractive.bg_stroke = Stroke::new(1., Color32::from_white_alpha(30));
        for (widget, amount) in [
            (&mut v.widgets.inactive, 0.09),
            (&mut v.widgets.hovered, 0.23),
            (&mut v.widgets.active, 0.36),
        ] {
            widget.corner_radius = 6.into();
            widget.bg_fill = self.surface().lerp_to_gamma(accent, amount);
            widget.weak_bg_fill = self.surface().lerp_to_gamma(accent, amount * 0.65);
            widget.bg_stroke = Stroke::new(1., accent.gamma_multiply(amount * 1.35));
            widget.fg_stroke = Stroke::new(1.6, accent);
        }
        style.spacing.item_spacing = vec2(8., 6.);
        style.spacing.button_padding = vec2(10., 5.);
        style.spacing.slider_rail_height = 4.;
        style.spacing.slider_width = 172.;
        style.spacing.interact_size.y = 22.;
        for (kind, size) in [
            (egui::TextStyle::Body, 14.),
            (egui::TextStyle::Button, 14.),
            (egui::TextStyle::Small, 12.),
            (egui::TextStyle::Heading, 20.),
        ] {
            style
                .text_styles
                .insert(kind, egui::FontId::proportional(size));
        }
        ctx.set_style_of(egui::Theme::Dark, style);
        ctx.set_theme(egui::Theme::Dark);
    }
}

pub(super) fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let folder = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:/Windows"))
        .join("Fonts");
    for (family, name) in [
        (egui::FontFamily::Proportional, "Roboto"),
        (egui::FontFamily::Monospace, "RobotoMono"),
    ] {
        if let Ok(bytes) = std::fs::read(folder.join(format!("{name}_Regular.ttf"))) {
            fonts
                .font_data
                .insert(name.into(), egui::FontData::from_owned(bytes).into());
            fonts
                .families
                .entry(family)
                .or_default()
                .insert(0, name.into());
        }
    }
    ctx.set_fonts(fonts);
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) struct Appearance {
    pub theme: Theme,
    pub opacity: u8,
    pub left: bool,
    pub right: bool,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: Theme::GoldenOrbit,
            opacity: 45,
            left: true,
            right: true,
        }
    }
}

impl Appearance {
    fn path() -> Option<PathBuf> {
        if cfg!(test) {
            return None;
        }
        Some(crate::presets::preset_path()?.with_file_name("appearance.json"))
    }
    pub fn load() -> Self {
        Self::path()
            .as_deref()
            .map(Self::load_from)
            .unwrap_or_default()
    }
    fn load_from(path: &std::path::Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|data| serde_json::from_slice::<Self>(&data).ok())
            .filter(|prefs| prefs.opacity <= 100)
            .unwrap_or_default()
    }
    pub fn save(self) -> Result<(), String> {
        if let Some(path) = Self::path() {
            self.save_to(&path)?;
        }
        Ok(())
    }
    fn save_to(self, path: &std::path::Path) -> Result<(), String> {
        if self.opacity > 100 {
            return Err("Background opacity must be at most 100%.".into());
        }
        let bytes = serde_json::to_vec(&self).map_err(|err| err.to_string())?;
        crate::project::write_atomic(path, &bytes)
    }
    fn panel(self) -> egui::Frame {
        egui::Frame::new()
            .fill(self.theme.surface().gamma_multiply(0.84))
            .stroke(Stroke::new(1., Color32::from_white_alpha(30)))
            .corner_radius(12)
            .inner_margin(egui::Margin::symmetric(16, 13))
            .outer_margin(7)
    }
}

// Render only one half. Mirrored UVs keep the ornament symmetric at every window size.
fn ornament() -> egui::ColorImage {
    let (w, h) = (960, 1080);
    let mut alpha = vec![0f32; w * h];
    let mut point = |x: f32, y: f32, strength: f32| {
        let x = x * w as f32;
        let y = y * h as f32;
        if !(0.0..(w - 1) as f32).contains(&x) || !(0.0..(h - 1) as f32).contains(&y) {
            return;
        }
        let index = y as usize * w + x as usize;
        let (u, v) = (x.fract(), y.fract());
        for (offset, weight) in [
            (0, (1. - u) * (1. - v)),
            (1, u * (1. - v)),
            (w, (1. - u) * v),
            (w + 1, u * v),
        ] {
            alpha[index + offset] += strength * weight;
        }
    };
    for line in 0..48 {
        let k = line as f32 / 47.;
        for i in 0..2200 {
            let t = i as f32 / 2200.;
            let wave = (TAU * (t * 1.56 + k * 0.23)).sin();
            let x = 1. - (1. - t).powi(2);
            let y = 0.05 + 0.044 * wave * (1. - t) + 0.61 * t.powi(6) + 0.06 * (k - 0.5);
            point(x, y, 0.26);
            point(x, 1. - y * 0.85, 0.12);
        }
    }
    for ring in 0..20 {
        for i in 0..10000 {
            let t = i as f32 / 10000. * TAU;
            let r = 0.19 + 0.047 * (14. * t + ring as f32 * 0.07).cos() + ring as f32 * 0.005;
            point(1.04 + r * t.cos(), 0.50 + r * t.sin(), 0.085);
        }
    }
    let pixels = alpha
        .into_iter()
        .enumerate()
        .map(|(i, a)| {
            let x = (i % w) as f32 / w as f32;
            let y = (i / w) as f32 / h as f32;
            let glow = (1. - (y * 6.).min(1.)) * (1. - x) * 0.36 + x.powi(6) * 0.18;
            Color32::from_white_alpha(((a + glow).min(1.) * 255.) as u8)
        })
        .collect();
    egui::ColorImage::new([w, h], pixels)
}

fn logo(ui: &mut egui::Ui, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.), egui::Sense::hover());
    for i in 0..12 {
        let axis = Vec2::angled(TAU * i as f32 / 12.);
        let points = (0..=32)
            .map(|j| {
                let t = TAU * j as f32 / 32.;
                rect.center() + axis * (11. + 8. * t.cos()) + axis.rot90() * 4. * t.sin()
            })
            .collect();
        ui.painter()
            .add(egui::Shape::line(points, Stroke::new(0.85, accent)));
    }
}

impl Studio {
    pub(super) fn backdrop(&mut self, ui: &egui::Ui) {
        let rect = ui.max_rect();
        let theme = self.appearance.theme;
        ui.painter().rect_filled(rect, 0., theme.base());
        if self.appearance.opacity == 0 {
            return;
        }
        let texture = self.ornament.get_or_insert_with(|| {
            ui.ctx().load_texture(
                "Mirrored ornament",
                ornament(),
                egui::TextureOptions::LINEAR,
            )
        });
        let tint = theme
            .accent()
            .gamma_multiply(self.appearance.opacity as f32 / 100.);
        let mut half = rect;
        half.set_right(rect.center().x);
        ui.painter().image(
            texture.id(),
            half,
            egui::Rect::from_min_max(pos2(1., 0.), pos2(0., 1.)),
            tint,
        );
        half = rect;
        half.set_left(rect.center().x);
        ui.painter().image(
            texture.id(),
            half,
            egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            tint,
        );
    }

    fn choose_theme(&mut self, theme: Theme, ctx: &egui::Context) {
        if self.appearance.theme != theme {
            self.appearance.theme = theme;
            self.appearance.left = true;
            self.appearance.right = theme == Theme::GoldenOrbit;
            theme.apply(ctx);
            ctx.request_repaint();
        }
    }

    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui) {
        let accent = self.appearance.theme.accent();
        let wide = ui.available_width() >= 1110.;
        egui::Panel::top("header")
            .exact_size(66.)
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 4)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if !wide {
                        ui.spacing_mut().item_spacing.x = 5.;
                        ui.spacing_mut().button_padding.x = 6.;
                    }
                    logo(ui, accent);
                    if wide {
                        ui.label(
                            RichText::new("Mandelbrot Studio")
                                .size(22.)
                                .strong()
                                .color(accent),
                        );
                        ui.add_space(12.);
                    }
                    ui.menu_button("Project", |ui| {
                        ui.set_min_width(230.);
                        self.project_controls(ui);
                    });
                    if ui.button("Save").clicked() {
                        self.save_project(false);
                    }
                    ui.menu_button("Edit", |ui| {
                        if ui
                            .add_enabled(
                                self.history.can_undo(),
                                egui::Button::new("Undo    Ctrl+Z"),
                            )
                            .clicked()
                        {
                            self.restore_edit(true);
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                self.history.can_redo(),
                                egui::Button::new("Redo    Ctrl+Y"),
                            )
                            .clicked()
                        {
                            self.restore_edit(false);
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                !self.timeline.tracks.is_empty(),
                                egui::Button::new("Remap keyframes…"),
                            )
                            .clicked()
                        {
                            self.map_current();
                            ui.close();
                        }
                    });
                    ui.menu_button("Inspect", |ui| {
                        self.inspection_buttons(ui);
                    });
                    ui.menu_button(self.appearance.theme.name(), |ui| {
                        ui.set_min_width(235.);
                        for theme in [Theme::GoldenOrbit, Theme::TidalBloom] {
                            if ui
                                .selectable_label(theme == self.appearance.theme, theme.name())
                                .clicked()
                            {
                                self.choose_theme(theme, ui.ctx());
                            }
                        }
                        ui.separator();
                        ui.label("Background opacity");
                        ui.add(
                            egui::Slider::new(&mut self.appearance.opacity, 0..=100).suffix("%"),
                        );
                    });
                    if wide
                        && let Some(name) =
                            self.project_files.path.as_ref().and_then(|p| p.file_name())
                    {
                        ui.add_sized(
                            egui::vec2((ui.available_width() - 470.).clamp(10., 235.), 24.),
                            egui::Label::new(RichText::new(name.to_string_lossy()).color(TEXT_DIM))
                                .truncate(),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Export video")
                                        .strong()
                                        .color(Color32::from_rgb(9, 20, 28)),
                                )
                                .fill(accent)
                                .min_size(vec2(106., 32.)),
                            )
                            .clicked()
                        {
                            self.video_open = true;
                        }
                        let ready = self.png_frame().is_some();
                        if ui
                            .add_enabled(ready, egui::Button::new("PNG"))
                            .on_hover_text("Save the displayed image as PNG")
                            .on_disabled_hover_text(
                                "Pause playback and wait for the finished image.",
                            )
                            .clicked()
                        {
                            self.export();
                        }
                        if ui
                            .selectable_label(self.timeline.open, "Timeline")
                            .clicked()
                        {
                            if self.timeline.open {
                                self.timeline.close();
                            } else {
                                self.timeline.open = true;
                            }
                        }
                        ui.separator();
                        let right_visible =
                            self.appearance.right && (wide || !self.appearance.left);
                        if ui
                            .selectable_label(right_visible, "Right")
                            .on_hover_text("Show or hide the colour and detail panel")
                            .clicked()
                        {
                            self.appearance.right = !right_visible;
                            if !wide && self.appearance.right {
                                self.appearance.left = false;
                            }
                        }
                        if ui
                            .toggle_value(&mut self.appearance.left, "Left")
                            .on_hover_text("Show or hide the controls panel")
                            .clicked()
                            && !wide
                            && self.appearance.left
                        {
                            self.appearance.right = false;
                        }
                    });
                });
            });
    }

    pub(super) fn side_panels(&mut self, ui: &mut egui::Ui) {
        let prefs = self.appearance;
        let both = ui.available_width() >= 1110.;
        if prefs.left {
            egui::Panel::left("left_panel")
                .exact_size(306.)
                .resizable(false)
                .frame(prefs.panel())
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("left_tools")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().slider_width = 170.;
                            self.sidebar(ui);
                        });
                });
        }
        if prefs.right && (both || !prefs.left) {
            egui::Panel::right("right_panel")
                .exact_size(306.)
                .resizable(false)
                .frame(prefs.panel())
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("right_tools")
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.inspector(ui));
                });
        }
    }

    pub(super) fn timeline_panel(&mut self, ui: &mut egui::Ui) {
        if !self.timeline.open {
            return;
        }
        let timing = self.video_timing();
        egui::Panel::bottom("animation_timeline")
            .resizable(true)
            .min_size(206.)
            .default_size(252.)
            .max_size(390.)
            .frame(self.appearance.panel())
            .show(ui, |ui| {
                self.timeline.history_buttons = (self.history.can_undo(), self.history.can_redo());
                let changed = self.timeline.show(ui, timing, self.formula.parameters());
                if let Some(undo) = self.timeline.restore.take() {
                    self.restore_edit(undo);
                }
                self.needs_render |= changed;
            });
    }

    pub(super) fn artwork(&mut self, ui: &mut egui::Ui) {
        let mut frame = self.appearance.panel().inner_margin(0);
        frame.fill = self.appearance.theme.base();
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(14, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let title = if let Some(time) =
                            self.displayed.as_ref().and_then(|frame| frame.time)
                        {
                            format!("Timeline  ·  {time:.2} s")
                        } else if self.timeline.preview {
                            "Timeline  ·  Rendering…".into()
                        } else if self.formula.enabled {
                            "Custom formula".into()
                        } else {
                            "Mandelbrot set".into()
                        };
                        ui.label(
                            RichText::new(title)
                                .color(self.appearance.theme.accent())
                                .strong(),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if self.timeline.preview {
                                if ui.button("Back to live").clicked() {
                                    self.timeline.pause();
                                    self.timeline.preview = false;
                                    self.needs_render = true;
                                }
                            } else {
                                for (label, step) in [("+", 0.1), ("−", -0.1)] {
                                    if ui.button(label).clicked() {
                                        self.view.zoom =
                                            (self.view.zoom + step).clamp(0., self.zoom_limit());
                                        self.needs_render = true;
                                    }
                                }
                                ui.label(format!("10^{:.2} ×", self.view.zoom));
                            }
                        });
                    });
                });
            let mut area = ui.available_size();
            area.y = (area.y - 42.).max(1.);
            ui.allocate_ui(area, |ui| self.canvas(ui));
            ui.horizontal(|ui| {
                ui.add_space(7.);
                let status = if self.formula.can_render() {
                    self.status.as_str()
                } else {
                    "Fix the formula to resume the preview"
                };
                ui.add(
                    egui::Label::new(RichText::new(status).size(13.).color(TEXT_DIM)).truncate(),
                )
                .on_hover_text(status);
            });
        });
    }

    pub(super) fn messages(&mut self, ui: &mut egui::Ui) {
        let count = [
            &self.png_status,
            &self.project_files.status,
            &self.video_status,
        ]
        .into_iter()
        .filter(|message| !message.is_empty())
        .count()
            + usize::from(self.project_files.autosave_error.is_some());
        if count == 0 {
            return;
        }
        // Panels clip to their current size, including on the first error frame.
        let spacing = ui.spacing().item_spacing.y;
        let row = ui
            .spacing()
            .interact_size
            .y
            .max(ui.text_style_height(&egui::TextStyle::Body));
        egui::Panel::bottom("notifications")
            .resizable(false)
            .exact_size(10. + count as f32 * (row + spacing) - spacing)
            .frame(
                egui::Frame::new()
                    .fill(self.appearance.theme.surface())
                    .inner_margin(5),
            )
            .show(ui, |ui| {
                if let Some(error) = &self.project_files.autosave_error {
                    ui.add(
                        egui::Label::new(RichText::new(error).color(Color32::LIGHT_RED)).truncate(),
                    )
                    .on_hover_text(error);
                }
                for message in [
                    &mut self.png_status,
                    &mut self.project_files.status,
                    &mut self.video_status,
                ] {
                    if message.is_empty() {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        if ui.small_button("×").clicked() {
                            message.clear();
                        }
                        ui.add(egui::Label::new(message.as_str()).truncate())
                            .on_hover_text(message.as_str());
                    });
                }
            });
    }
}

#[test]
fn preferences_persist_and_invalid_preferences_preserve_the_last_good_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prefs/appearance.json");
    let prefs = Appearance {
        theme: Theme::TidalBloom,
        opacity: 23,
        left: false,
        right: true,
    };
    prefs.save_to(&path).unwrap();
    assert!(Appearance::load_from(&path) == prefs);
    assert!(
        Appearance {
            opacity: 255,
            ..prefs
        }
        .save_to(&path)
        .is_err()
    );
    assert!(Appearance::load_from(&path) == prefs);
}
