#[cfg(test)]
use super::Palette;
use super::{
    Studio, TEXT_DIM,
    menu::{self, Mark},
};
use eframe::egui::{self, Color32, RichText, Stroke, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;
use std::path::PathBuf;

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

macro_rules! themes {
    ($($(#[$attr:meta])* $variant:ident $label:literal $base:literal $surface:literal $accent:literal $petals:literal $ripple:literal;)+) => {
        #[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
        pub(super) enum Theme { $($(#[$attr])* $variant,)+ }
        impl Theme {
            const ALL: &[Self] = &[$(Self::$variant,)+];
            fn name(self) -> &'static str {
                match self { $(Self::$variant => $label,)+ }
            }
            pub fn accent(self) -> Color32 {
                match self { $(Self::$variant => rgb($accent),)+ }
            }
            fn base(self) -> Color32 {
                match self { $(Self::$variant => rgb($base),)+ }
            }
            fn surface(self) -> Color32 {
                match self { $(Self::$variant => rgb($surface),)+ }
            }
            fn motif(self) -> (f32, f32) {
                match self { $(Self::$variant => ($petals, $ripple),)+ }
            }
        }
    };
}

themes! {
    // Identity, display name, canvas, surface, accent, petal count and ribbon frequency.
    #[default]
    GoldenOrbit   "Golden Orbit"    0x0c0e19 0x191a2a 0xf2ca92 14. 1.56;
    TidalBloom    "Tidal Bloom"     0x06121a 0x0e242e 0x74e0da  8. 1.10;
    NeonRain      "Neon Rain"       0x040627 0x1c1a47 0x63faff 18. 3.10;
    Amethyst      "Amethyst"        0x120e25 0x251d3e 0xc5a4ff  6. 2.20;
    Sakura        "Sakura"          0x1a0e1a 0x322031 0xffbcca  5. 1.25;
    Midnight      "Midnight"        0x060f25 0x111f3f 0x8bbcff 16. 2.50;
    CopperDusk    "Copper Dusk"     0x19100e 0x30201c 0xf9ad7b 10. 0.80;
    MintForest    "Mint Forest"     0x081711 0x142c23 0x87eab2 12. 1.85;
    CherryFizz    "Cherry Fizz"     0x1c0914 0x361323 0xff839d  7. 2.90;
    Starfruit     "Starfruit"       0x0e1609 0x1d2d15 0xccf773  5. 1.70;
    Glacier       "Glacier"         0x101820 0x1c2a36 0xc0eeff  6. 0.70;
    Graphite      "Graphite"        0x101113 0x232426 0xe0e2e6 24. 1.40;
    Ultraviolet   "Ultraviolet"     0x14061f 0x2e1244 0xef9fff  9. 2.70;
    RetroGold     "Retro Gold"      0x161207 0x2b2516 0xffdd55 12. 3.30;
}

impl Theme {
    fn choice(self, ui: &mut egui::Ui, selected: bool) -> egui::Response {
        let accent = self.accent();
        let swatch = egui::Atom::paint(vec2(12., 12.), move |ui, args| {
            let centre = args.rect.center();
            ui.painter().circle_filled(centre, 5., accent);
            if selected {
                ui.painter().circle_filled(centre, 2., self.base());
            }
        });
        let label = RichText::new(self.name()).color(accent);
        let button = egui::Button::selectable(selected, (swatch, label, egui::Atom::grow()));
        ui.add_sized([142., 29.], button)
    }

    pub fn apply(self, ctx: &egui::Context) {
        let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
        let accent = self.accent();
        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = self.base();
        v.window_fill = self.surface();
        v.window_stroke = Stroke::new(1., self.surface().lerp_to_gamma(accent, 0.32));
        v.window_corner_radius = 12.into();
        v.faint_bg_color = self.base().lerp_to_gamma(self.surface(), 0.5);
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
        ] {
            style
                .text_styles
                .insert(kind, egui::FontId::proportional(size));
        }
        style.text_styles.insert(
            egui::TextStyle::Heading,
            egui::FontId::new(21., heading_family()),
        );
        ctx.set_style_of(egui::Theme::Dark, style);
        ctx.set_theme(egui::Theme::Dark);
    }
}

const HEADING_FONT: &str = "Chakra Petch SemiBold";

fn heading_family() -> egui::FontFamily {
    egui::FontFamily::Name(HEADING_FONT.into())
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
    fonts.font_data.insert(
        HEADING_FONT.into(),
        egui::FontData::from_static(include_bytes!(
            "../../assets/fonts/ChakraPetch-SemiBold.ttf"
        ))
        .into(),
    );
    let mut headings = fonts.families[&egui::FontFamily::Proportional].clone();
    headings.insert(0, HEADING_FONT.into());
    fonts.families.insert(heading_family(), headings);
    ctx.set_fonts(fonts);
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) struct Appearance {
    #[serde(default)]
    pub locks: u64,
    #[serde(default)]
    pub fast_motion: bool,
    #[serde(default)]
    pub adaptive: bool,
    #[serde(default)]
    pub auto_benchmark: bool,
    #[serde(default = "default_target")]
    pub target_fps: u32,
    #[serde(default = "default_floor")]
    pub floor: usize,
    pub theme: Theme,
    pub opacity: u8,
    pub left: bool,
    pub right: bool,
    // Older preferences coupled tabbed controls to Tidal Bloom.
    #[serde(default)]
    tabbed: Option<bool>,
    #[serde(default = "wheel_default")]
    pub wheel_percent: u16,
    #[serde(default = "smoothing_default")]
    pub smoothing_ms: u16,
    #[serde(default = "updates_enabled")]
    pub check_updates: bool,
}
fn updates_enabled() -> bool {
    true
}
fn default_target() -> u32 {
    30
}
fn default_floor() -> usize {
    640
}
fn wheel_default() -> u16 {
    100
}
fn smoothing_default() -> u16 {
    36
}

impl Appearance {
    fn valid(&self) -> bool {
        (5..=60).contains(&self.target_fps)
            && (128..=3840).contains(&self.floor)
            && self.opacity <= 100
            && (25..=300).contains(&self.wheel_percent)
            && self.smoothing_ms <= 100
    }
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            locks: 0,
            fast_motion: false,
            adaptive: false,
            auto_benchmark: false,
            target_fps: default_target(),
            floor: default_floor(),
            theme: Theme::GoldenOrbit,
            opacity: 45,
            left: true,
            right: true,
            tabbed: Some(false),
            wheel_percent: wheel_default(),
            smoothing_ms: smoothing_default(),
            check_updates: updates_enabled(),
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
            .filter(Self::valid)
            .unwrap_or_default()
    }
    pub fn save(self) -> Result<(), String> {
        if let Some(path) = Self::path() {
            self.save_to(&path)?;
        }
        Ok(())
    }
    fn save_to(self, path: &std::path::Path) -> Result<(), String> {
        if !self.valid() {
            return Err("Appearance or zoom preference outside its range.".into());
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
fn ornament(theme: Theme) -> egui::ColorImage {
    let (petals, ripple) = theme.motif();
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
            let wave = (TAU * (t * ripple + k * 0.23)).sin();
            let x = 1. - (1. - t).powi(2);
            let y = 0.05 + 0.044 * wave * (1. - t) + 0.61 * t.powi(6) + 0.06 * (k - 0.5);
            point(x, y, 0.26);
            point(x, 1. - y * 0.85, 0.12);
        }
    }
    for ring in 0..20 {
        for i in 0..10000 {
            let t = i as f32 / 10000. * TAU;
            let r = 0.19 + 0.047 * (petals * t + ring as f32 * 0.07).cos() + ring as f32 * 0.005;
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

// A full cycle includes the transition from the last stop back to the first.
// Only two vertices per stop are needed, even when previewing the entire library.
pub(super) fn swatch(ui: &egui::Ui, rect: egui::Rect, stops: &[[u8; 3]]) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let mut mesh = egui::Mesh::default();
    for i in 0..=stops.len() {
        let [r, g, b] = stops[i % stops.len()];
        let colour = Color32::from_rgb(r, g, b);
        let x = rect.left() + rect.width() * (i as f32 / stops.len() as f32);
        mesh.colored_vertex(pos2(x, rect.top()), colour);
        mesh.colored_vertex(pos2(x, rect.bottom()), colour);
        if i > 0 {
            let j = 2 * (i as u32 - 1);
            mesh.add_triangle(j, j + 1, j + 2);
            mesh.add_triangle(j + 1, j + 2, j + 3);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

impl Studio {
    pub(super) fn tabbed(&self) -> bool {
        self.appearance
            .tabbed
            .unwrap_or(self.appearance.theme == Theme::TidalBloom)
    }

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
                ornament(theme),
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
            self.appearance.tabbed = Some(self.tabbed());
            self.appearance.theme = theme;
            self.ornament = None;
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
                        ui.spacing_mut().item_spacing.x = 4.;
                        ui.spacing_mut().button_padding.x = 4.;
                    }
                    let logo = super::dialogue::brand_image(ui, 38., wide)
                        .interact(egui::Sense::click())
                        .on_hover_text("About GenBrot");
                    if logo.clicked() {
                        self.about_open = true;
                    }
                    if wide {
                        ui.add_space(12.);
                    }
                    let dirty = self.coordinate_dirty
                        || self.project_files.is_dirty(&self.project_snapshot());
                    menu::popup(
                        ui,
                        Mark::Folder,
                        if dirty { "Project *" } else { "Project" },
                        342.,
                        |ui| {
                            if dirty {
                                ui.small("Unsaved changes");
                            }
                            self.project_controls(ui);
                        },
                    );
                    if Mark::Save.action(ui, "Save").clicked() {
                        self.save_project(false);
                    }
                    menu::popup(ui, Mark::Edit, "Edit", 295., |ui| {
                        if ui
                            .add_enabled(
                                self.history.can_undo(),
                                Mark::Undo.row("Undo").shortcut_text("Ctrl+Z"),
                            )
                            .clicked()
                        {
                            self.restore_edit(true);
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                self.history.can_redo(),
                                Mark::Redo.row("Redo").shortcut_text("Ctrl+Y"),
                            )
                            .clicked()
                        {
                            self.restore_edit(false);
                            ui.close();
                        }
                        ui.separator();
                        if ui
                            .add(Mark::Shuffle.row("Randomise camera and effects"))
                            .clicked()
                        {
                            self.randomise_both();
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                !self.timeline.tracks.is_empty(),
                                Mark::Keys.row("Remap keyframes…"),
                            )
                            .clicked()
                        {
                            self.map_current();
                            ui.close();
                        }
                    });
                    menu::popup(ui, Mark::Inspect, "Inspect", 270., |ui| {
                        self.inspection_buttons(ui);
                    });
                    menu::popup(ui, Mark::Themes, "Themes", 334., |ui| {
                        egui::Grid::new("theme_choices")
                            .num_columns(2)
                            .spacing(vec2(6., 4.))
                            .show(ui, |ui| {
                                for (i, &theme) in Theme::ALL.iter().enumerate() {
                                    if theme.choice(ui, self.appearance.theme == theme).clicked() {
                                        self.choose_theme(theme, ui.ctx());
                                    }
                                    if i % 2 == 1 {
                                        ui.end_row();
                                    }
                                }
                            });
                        ui.separator();
                        ui.label("Background opacity");
                        ui.add(
                            egui::Slider::new(&mut self.appearance.opacity, 0..=100).suffix("%"),
                        );
                        let mut tabbed = self.tabbed();
                        if ui.checkbox(&mut tabbed, "Tabbed sidebar").changed() {
                            self.appearance.tabbed = Some(tabbed);
                        }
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
                        let ink = Color32::from_rgb(9, 20, 28);
                        if ui
                            .add(
                                egui::Button::new((
                                    Mark::Video.icon_with_color(Some(ink)),
                                    RichText::new("Export video").strong().color(ink),
                                ))
                                .fill(accent)
                                .min_size(vec2(106., 32.)),
                            )
                            .clicked()
                        {
                            self.video_open = true;
                        }
                        self.png_controls(ui);
                        if ui
                            .add(
                                egui::Button::selectable(
                                    self.timeline.open,
                                    (Mark::Timeline.icon(), "Timeline"),
                                )
                                .min_size(vec2(0., 32.)),
                            )
                            .clicked()
                        {
                            if self.timeline.open {
                                self.timeline.close();
                            } else {
                                self.timeline.open = true;
                            }
                        }
                    });
                });
            });
    }

    fn sidebar_heading(&mut self, ui: &mut egui::Ui, left: bool, show_right: bool) {
        if left && self.tabbed() {
            let tabs = ["Explore", "Formula", "Colour"];
            let tabs = if show_right { &tabs[..2] } else { &tabs[..] };
            if self.sidebar_tab >= tabs.len() {
                self.sidebar_tab = 0;
            }
            ui.spacing_mut().button_padding.x = 7.;
            ui.spacing_mut().item_spacing.x = 5.;
            for (index, label) in tabs.iter().enumerate() {
                ui.selectable_value(
                    &mut self.sidebar_tab,
                    index,
                    RichText::new(*label).heading().size(15.),
                );
            }
        } else {
            let title = if left { "Formula" } else { "Colour" };
            ui.label(
                RichText::new(title)
                    .heading()
                    .color(self.appearance.theme.accent()),
            );
        }
    }

    pub(super) fn side_panels(&mut self, ui: &mut egui::Ui) {
        let prefs = self.appearance;
        let wide = ui.available_width() >= 1110.;
        let show_right = prefs.right && (wide || !prefs.left);
        for (left, expanded) in [(true, prefs.left), (false, show_right)] {
            let panel = if left {
                egui::Panel::left("left_panel")
            } else {
                egui::Panel::right("right_panel")
            };
            let frame = if expanded {
                prefs.panel().stroke(Stroke::NONE)
            } else {
                egui::Frame::NONE.inner_margin(egui::Margin::symmetric(6, 20))
            };
            panel
                .exact_size(if expanded { 306. } else { 42. })
                .resizable(false)
                .show_separator_line(false)
                .frame(frame)
                .show(ui, |ui| {
                    let toggle = |ui: &mut egui::Ui| {
                        let (_, rect) = ui.allocate_space(vec2(30., 30.));
                        super::icons::Icon::Sidebar { left, expanded }
                            .button(ui, rect, egui::Id::unique(("toggle-sidebar", left)))
                            .clicked()
                    };
                    let clicked = if expanded {
                        ui.horizontal(|ui| {
                            if left {
                                self.sidebar_heading(ui, true, show_right);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    toggle,
                                )
                                .inner
                            } else {
                                let clicked = toggle(ui);
                                self.sidebar_heading(ui, false, show_right);
                                clicked
                            }
                        })
                        .inner
                    } else {
                        toggle(ui)
                    };
                    if clicked {
                        if left {
                            self.appearance.left = !expanded;
                            if !wide && !expanded {
                                self.appearance.right = false;
                            }
                        } else {
                            self.appearance.right = !expanded;
                            if !wide && !expanded {
                                self.appearance.left = false;
                            }
                        }
                        ui.ctx().request_repaint();
                    }
                    if expanded {
                        egui::ScrollArea::vertical()
                            .id_salt(if left { "left_tools" } else { "right_tools" })
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if left {
                                    ui.spacing_mut().slider_width = 170.;
                                    self.sidebar(ui, show_right);
                                } else {
                                    self.inspector(ui);
                                }
                            });
                    }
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
            .min_size(240.)
            .default_size(296.)
            .max_size(390.)
            .frame(self.appearance.panel())
            .show(ui, |ui| {
                self.timeline.history_buttons = (self.history.can_undo(), self.history.can_redo());
                let changed =
                    self.timeline
                        .show(ui, timing, self.formula.parameters(), &self.colours);
                if let Some(undo) = self.timeline.restore.take() {
                    self.restore_edit(undo);
                }
                self.needs_render |= changed;
            });
    }

    pub(super) fn artwork(&mut self, ui: &mut egui::Ui) {
        let mut frame = self.appearance.panel().stroke(Stroke::NONE).inner_margin(0);
        frame.fill = self.appearance.theme.base();
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(14, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let title = if let Some(time) =
                            self.displayed.as_ref().and_then(|frame| frame.time)
                        {
                            if self.video_options.ping_pong || self.video_options.repeat_count > 1 {
                                format!("Source  ·  {time:.2} s")
                            } else {
                                format!("Timeline  ·  {time:.2} s")
                            }
                        } else if self.timeline.preview {
                            "Timeline  ·  Rendering…".into()
                        } else if self.formula.enabled {
                            "Custom formula".into()
                        } else {
                            "Mandelbrot set".into()
                        };
                        ui.label(
                            RichText::new(title)
                                .heading()
                                .size(16.)
                                .color(self.appearance.theme.accent()),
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
                                        self.zoom_from_centre(step);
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
                if let Some(frame) = &self.displayed {
                    ui.small(format!("{} × {}", frame.size[0], frame.size[1]))
                        .on_hover_text(&self.preview_info);
                }
                if ui.available_width()>315. {
                    ui.small(format!("{:.0} ms · {:.0} MiB",self.performance.latency_ms,crate::fractal::sample_usage() as f64/1048576.)).on_hover_text("Last complete preview through colouring, and live sample memory across all jobs. Excludes textures, FFmpeg and other app memory.");
                }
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
        tabbed: Some(true),
        wheel_percent: 175,
        smoothing_ms: 18,
        check_updates: false,
        locks: 0x123456789,
        fast_motion: true,
        adaptive: true,
        auto_benchmark: true,
        target_fps: 24,
        floor: 960,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_camera_contrasts_with_every_theme() {
        let ctx = egui::Context::default();
        let mut studio = Studio::with_context(&ctx);
        for &theme in Theme::ALL {
            studio.appearance.theme = theme;
            theme.apply(&ctx);
            let mut draw = || {
                crate::app::headless(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(1440., 900.),
                        )),
                        ..Default::default()
                    },
                    |ui| studio.toolbar(ui),
                )
            };
            let _ = draw();
            let frame = draw();
            let label = frame
                .shapes
                .iter()
                .find_map(|item| match &item.shape {
                    egui::Shape::Text(t) if t.galley.job.text == "Export video" => {
                        Some(t.galley.rect.translate(t.pos.to_vec2()))
                    }
                    _ => None,
                })
                .unwrap();
            let camera = frame.shapes.iter().find_map(|item| match &item.shape {
                egui::Shape::Rect(r)
                    if r.rect.size() == vec2(9., 10.)
                        && (label.left() - r.rect.center().x).abs() < 28.
                        && (label.center().y - r.rect.center().y).abs() < 4. =>
                {
                    Some(r.stroke.color)
                }
                _ => None,
            });
            assert_eq!(
                camera,
                Some(Color32::from_rgb(9, 20, 28)),
                "{}",
                theme.name()
            );
            assert_ne!(camera, Some(theme.accent()));
        }
    }

    #[test]
    fn themes_migrate_and_preserve_panels_and_opacity() {
        let ctx = egui::Context::default();
        let mut studio = Studio::with_context(&ctx);
        studio.appearance = serde_json::from_str(
            r#"{"theme":"TidalBloom","opacity":39,"left":false,"right":true}"#,
        )
        .unwrap();
        assert!(studio.tabbed());
        let mut accents = std::collections::HashSet::new();
        for &theme in Theme::ALL {
            studio.choose_theme(theme, &ctx);
            let bytes = serde_json::to_vec(&studio.appearance).unwrap();
            let loaded: Appearance = serde_json::from_slice(&bytes).unwrap();
            assert!(loaded == studio.appearance && loaded.theme == theme);
            assert!(studio.tabbed() && !loaded.left && loaded.right);
            assert_eq!(loaded.opacity, 39);
            assert!(accents.insert(theme.accent()));
            let visuals = &ctx.style_of(egui::Theme::Dark).visuals;
            assert_eq!(visuals.window_fill, theme.surface());
            assert_eq!(visuals.hyperlink_color, theme.accent());
        }
        studio.appearance.tabbed = Some(false);
        studio.choose_theme(Theme::TidalBloom, &ctx);
        assert!(!studio.tabbed());
    }

    #[test]
    fn sidebar_icons_reopen_both_panels_at_small_and_large_sizes() {
        for (width, tabbed) in [(850., false), (850., true), (1440., false), (1440., true)] {
            let ctx = egui::Context::default();
            let mut app = Studio::with_context(&ctx);
            app.appearance.tabbed = Some(tabbed);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 600.));
            let draw = |app: &mut Studio, events| {
                crate::app::headless(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        app.toolbar(ui);
                        app.side_panels(ui);
                    },
                )
            };
            let toggle = |app: &mut Studio, left: bool| {
                // egui hit-tests against the preceding pass. Let the new layout
                // replace the previous button rect before targeting it.
                draw(app, vec![]);
                draw(app, vec![]);
                let id = egui::Id::unique(("toggle-sidebar", left));
                let response = ctx.read_response(id).unwrap();
                assert!(screen.contains_rect(response.rect) && response.rect.top() > 66.);
                let pos = response.rect.center();
                let press = |pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                draw(
                    app,
                    vec![egui::Event::PointerMoved(pos), press(true), press(false)],
                );
            };
            draw(&mut app, vec![]);
            let output = draw(&mut app, vec![]);
            for item in output.shapes {
                if let egui::Shape::Text(text) = item.shape {
                    assert!(!matches!(text.galley.job.text.as_str(), "Left" | "Right"));
                }
            }
            if width < 1110. {
                toggle(&mut app, false);
                assert!(app.appearance.right && !app.appearance.left);
                toggle(&mut app, true);
                assert!(app.appearance.left && !app.appearance.right);
            } else {
                toggle(&mut app, false);
                assert!(!app.appearance.right && app.appearance.left);
            }
            toggle(&mut app, true);
            assert!(!app.appearance.left && !app.appearance.right);
            toggle(&mut app, false);
            assert!(app.appearance.right && !app.appearance.left);
            toggle(&mut app, true);
            assert!(app.appearance.left);
            assert_eq!(app.appearance.right, width >= 1110.);
        }
    }
    fn click(pos: egui::Pos2) -> Vec<egui::Event> {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        vec![egui::Event::PointerMoved(pos), button(true), button(false)]
    }

    #[test]
    fn silk_header_opens_about_at_both_layout_sizes() {
        for width in [850., 1400.] {
            let ctx = egui::Context::default();
            let mut studio = Studio::with_context(&ctx);
            let mut draw = |events| {
                crate::app::headless(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(width, 640.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        studio.toolbar(ui);
                        if studio.about_open {
                            studio.show_about(&ctx);
                        }
                    },
                )
            };
            draw(vec![]);
            draw(click(egui::pos2(35., 32.)));
            let output = draw(vec![]);
            assert!(output.shapes.iter().any(|item|matches!(&item.shape,egui::Shape::Text(t) if t.galley.job.text.contains("02A Silk"))));
            draw(vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }]);
            assert!(!studio.about_open);
        }
    }

    #[test]
    fn project_menu_opens_the_latest_release_only_on_click() {
        let ctx = egui::Context::default();
        let mut studio = Studio::with_context(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(850., 600.));
        let mut draw = |events| {
            crate::app::headless(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| studio.toolbar(ui),
            )
        };
        let centre = |frame: &egui::FullOutput, label: &str| {
            frame
                .shapes
                .iter()
                .find_map(|item| match &item.shape {
                    egui::Shape::Text(t) if t.galley.job.text == label => {
                        let rect = t.galley.rect.translate(t.pos.to_vec2());
                        assert!(screen.contains_rect(rect));
                        Some(rect.center())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {label}"))
        };
        let _ = draw(vec![]);
        let project = centre(&draw(vec![]), "Project");
        let _ = draw(click(project));
        let _ = draw(vec![]);
        let menu = draw(vec![]);
        centre(&menu, concat!("GenBrot v", env!("CARGO_PKG_VERSION")));
        let updates = centre(&menu, "View updates on GitHub…");
        let urls = |frame: egui::FullOutput| {
            frame
                .platform_output
                .commands
                .into_iter()
                .filter_map(|command| match command {
                    egui::OutputCommand::OpenUrl(link) => Some(link.url),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert!(urls(menu).is_empty());
        assert_eq!(
            urls(draw(click(updates))),
            ["https://github.com/cantwalkwontrun/GenBrot/releases/latest"]
        );
    }

    #[test]
    fn theme_columns_align_and_palette_selection_updates_the_preview() {
        let ctx = egui::Context::default();
        let mut studio = Studio::with_context(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(850., 600.));
        let mut draw = |events| {
            let frames = crate::app::headless(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    studio.toolbar(ui);
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.set_max_width(250.);
                        studio.palette_browser(ui);
                    });
                },
            );
            let mut labels = std::collections::HashMap::new();
            let mut dots = Vec::new();
            for item in frames.shapes {
                if let egui::Shape::Circle(dot) = &item.shape
                    && dot.radius == 5.0
                {
                    dots.push(dot.center);
                }
                if let egui::Shape::Text(text) = item.shape {
                    let bounds = text.galley.rect.translate(text.pos.to_vec2());
                    if screen.contains_rect(bounds) && item.clip_rect.intersects(bounds) {
                        labels.insert(text.galley.job.text.clone(), bounds);
                    }
                }
            }
            (labels, dots)
        };
        draw(vec![]);
        let (labels, _) = draw(vec![]);
        draw(click(labels["Themes"].center()));
        draw(vec![]);
        let (labels, dots) = draw(vec![]);
        let columns = [labels["Golden Orbit"].left(), labels["Tidal Bloom"].left()];
        assert!(columns[1] - columns[0] > 140.);
        for (i, theme) in Theme::ALL.iter().enumerate() {
            let bounds = labels[theme.name()];
            let left = columns[i % 2];
            assert!((bounds.left() - left).abs() < 1., "{}", theme.name());
            assert!(
                dots.iter().any(|dot| {
                    (dot.y - bounds.center().y).abs() < 1. && (6.0..22.0).contains(&(left - dot.x))
                }),
                "Missing swatch for {}",
                theme.name()
            );
        }
        assert!(labels.contains_key("Tabbed sidebar"));
        draw(click(labels["Themes"].center()));
        let (labels, _) = draw(vec![]);
        draw(click(labels["Ember"].center()));
        draw(vec![]);
        let (labels, _) = draw(vec![]);
        draw(click(labels["Ocean"].center()));
        assert_eq!(studio.colours.palette, Palette::Ocean);
        assert!(studio.needs_colour);
    }
}
