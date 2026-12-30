use super::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Clone, Default, Serialize, Deserialize)]
struct Library {
    pins: BTreeSet<String>,
    named: BTreeMap<String, Vec<[u8; 3]>>,
}

impl Library {
    fn read(path: &std::path::Path) -> Result<Self, String> {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.to_string()),
        };
        let data: Self = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if data
            .named
            .iter()
            .any(|(key, stops)| key.trim().is_empty() || !(2..=8).contains(&stops.len()))
        {
            return Err("Invalid saved palette.".into());
        }
        Ok(data)
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Vision {
    #[default]
    Normal,
    Protan,
    Deutan,
    Tritan,
    Grey,
}

impl Vision {
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Original colours",
            Self::Protan => "Protanopia",
            Self::Deutan => "Deuteranopia",
            Self::Tritan => "Tritanopia",
            Self::Grey => "Greyscale",
        }
    }

    // Approximate full-deficiency transforms in linear RGB. This is a display
    // aid only. The editor, PNG bytes and MP4 always use the original colours.
    fn map(self, rgb: [u8; 3]) -> [u8; 3] {
        let matrix = match self {
            Self::Normal => return rgb,
            Self::Protan => [
                [0.1523, 1.0526, -0.2049],
                [0.1145, 0.7863, 0.0992],
                [-0.0039, -0.0481, 1.052],
            ],
            Self::Deutan => [
                [0.3673, 0.8606, -0.2279],
                [0.2801, 0.6725, 0.0474],
                [-0.0118, 0.043, 0.9688],
            ],
            Self::Tritan => [
                [1.2555, -0.0767, -0.1788],
                [-0.0784, 0.9308, 0.1476],
                [0.0047, 0.6914, 0.3039],
            ],
            Self::Grey => [[0.2126, 0.7152, 0.0722]; 3],
        };
        let [r, g, b] = rgb.map(egui::ecolor::linear_f32_from_gamma_u8);
        matrix.map(|[a, d, c]| egui::ecolor::gamma_u8_from_linear_f32(a * r + d * g + c * b))
    }

    pub fn display(self, size: [usize; 2], rgba: &[u8]) -> egui::ColorImage {
        let mut image = egui::ColorImage::from_rgba_unmultiplied(size, rgba);
        if self != Self::Normal {
            use rayon::prelude::*;
            image.pixels_mut().par_iter_mut().for_each(|px| {
                let [r, g, b] = self.map([px.r(), px.g(), px.b()]);
                *px = Color32::from_rgb(r, g, b);
            });
        }
        image
    }
}

#[derive(Default)]
pub(super) struct Browser {
    data: Library,
    path: Option<PathBuf>,
    search: String,
    name: String,
    pinned_only: bool,
    message: String,
    pub vision: Vision,
}

impl Browser {
    pub fn load(path: Option<PathBuf>) -> Self {
        let mut browser = Self {
            path,
            ..Default::default()
        };
        if let Some(file) = &browser.path {
            match Library::read(file) {
                Ok(data) => browser.data = data,
                Err(error) => browser.message = format!("Could not read palettes. {error}"),
            }
        }
        browser
    }

    fn edit(
        &mut self,
        action: impl FnOnce(&mut Library) -> Result<(), String>,
    ) -> Result<(), String> {
        let path = self.path.as_ref().ok_or("Settings folder unavailable.")?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock()
            .map_err(|_| "Another window is saving palettes. Try again.")?;
        let mut data = Library::read(path)?;
        action(&mut data)?;
        crate::project::write_atomic(path, &serde_json::to_vec(&data).map_err(|e| e.to_string())?)?;
        self.data = data;
        Ok(())
    }

    fn set_pinned(&mut self, name: &str, pinned: bool) {
        self.message = self
            .edit(|data| {
                if pinned {
                    data.pins.insert(name.into());
                } else {
                    data.pins.remove(name);
                }
                Ok(())
            })
            .err()
            .unwrap_or_default();
    }

    fn save(&mut self, stops: &[[u8; 3]]) {
        let key = self.name.trim().to_owned();
        let result = self.edit(|data| {
            if key.is_empty() || key.chars().count() > 48 {
                return Err("Use a name of 1–48 characters.".into());
            }
            if Palette::ALL
                .iter()
                .any(|p| p.name().eq_ignore_ascii_case(&key))
                || data
                    .named
                    .keys()
                    .any(|name| name.to_lowercase() == key.to_lowercase())
            {
                return Err("Choose a new palette name.".into());
            }
            if !(2..=8).contains(&stops.len()) {
                return Err("Choose 2–8 stops.".into());
            }
            data.named.insert(key.clone(), stops.to_vec());
            Ok(())
        });
        self.message = match result {
            Ok(()) => {
                self.name.clear();
                format!("Saved {key}")
            }
            Err(e) => e,
        };
    }

    fn matches(&self, name: &str, family: &str) -> bool {
        let term = self.search.trim().to_lowercase();
        (!self.pinned_only || self.data.pins.contains(name))
            && (name.to_lowercase().contains(&term) || family.to_lowercase().contains(&term))
    }

    fn row(&mut self, ui: &mut egui::Ui, name: &str, stops: &[[u8; 3]], selected: bool) -> bool {
        let pinned = self.data.pins.contains(name);
        let mut clicked = false;
        ui.horizontal(|ui| {
            if ui
                .add_sized(
                    [24., 24.],
                    egui::Button::new(if pinned { "★" } else { "☆" }),
                )
                .on_hover_text(if pinned {
                    "Remove from favourites"
                } else {
                    "Add to favourites"
                })
                .clicked()
            {
                self.set_pinned(name, !pinned);
            }
            let row = ui
                .add_sized(
                    [(ui.available_width() - 72.).max(65.), 26.],
                    egui::Button::selectable(selected, name).truncate(),
                )
                .on_hover_text(name);
            let (rect, gradient) = ui.allocate_exact_size(egui::vec2(60., 15.), Sense::click());
            self.swatch(ui, rect, stops);
            clicked = row.clicked() || gradient.clicked();
        });
        clicked
    }

    fn swatch(&self, ui: &egui::Ui, rect: egui::Rect, stops: &[[u8; 3]]) {
        let mapped: Vec<_> = stops.iter().map(|&c| self.vision.map(c)).collect();
        super::appearance::swatch(ui, rect, &mapped);
    }
}

impl Studio {
    pub(super) fn palette_browser(&mut self, ui: &mut egui::Ui) {
        let lib = &mut self.library;
        let width = ui.available_width() - 8.;
        let current = &self.colours;
        let name = if current.palette == Palette::Custom {
            lib.data
                .named
                .iter()
                .find(|(_, stops)| **stops == current.custom)
                .map_or("Custom", |(name, _)| name.as_str())
        } else {
            current.palette.name()
        }
        .to_owned();
        ui.horizontal(|ui| {
            if ui
                .add(
                    egui::TextEdit::singleline(&mut lib.search)
                        .desired_width((width - 105.).max(64.))
                        .hint_text("Find palette…"),
                )
                .changed()
            {
                lib.message.clear();
            }
            ui.toggle_value(&mut lib.pinned_only, "Favourites");
        });
        if !lib.search.is_empty() || lib.pinned_only {
            ui.horizontal(|ui| {
                if ui.small_button("Clear filters").clicked() {
                    lib.search.clear();
                    lib.pinned_only = false;
                }
                ui.small("Open list for results");
            });
        }
        egui::ComboBox::from_id_salt("palette")
            .selected_text(name)
            .width(width)
            .height(350.)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                ui.set_min_width(width - 12.);
                ui.spacing_mut().item_spacing.y = 2.;
                let mut found = false;
                let mut family = "";
                let named = lib
                    .data
                    .named
                    .iter()
                    .filter(|(name, _)| lib.matches(name, "Saved"))
                    .map(|(n, s)| (n.clone(), s.clone()))
                    .collect::<Vec<_>>();
                if !named.is_empty() {
                    ui.strong("Saved gradients");
                }
                for (name, stops) in named {
                    found = true;
                    if lib.row(
                        ui,
                        &name,
                        &stops,
                        self.colours.palette == Palette::Custom && self.colours.custom == stops,
                    ) {
                        self.colours.palette = Palette::Custom;
                        self.colours.custom = stops;
                        self.selected_colour_stop = 0;
                        self.needs_colour = true;
                        ui.close();
                    }
                }
                for &palette in Palette::ALL {
                    if !lib.matches(palette.name(), palette.family()) {
                        continue;
                    }
                    found = true;
                    if family != palette.family() {
                        family = palette.family();
                        ui.add_space(4.);
                        ui.label(
                            RichText::new(family)
                                .small()
                                .strong()
                                .color(self.appearance.theme.accent()),
                        );
                    }
                    if lib.row(
                        ui,
                        palette.name(),
                        palette.stops(&self.colours.custom),
                        self.colours.palette == palette,
                    ) {
                        self.colours.palette = palette;
                        self.needs_colour = true;
                        ui.close();
                    }
                }
                if !found {
                    ui.label("No matches. Clear filters or pin a palette with the star.");
                }
            });
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width() - 2., 18.), Sense::hover());
        lib.swatch(ui, rect, self.colours.palette.stops(&self.colours.custom));
        response.on_hover_text("One complete cycle, including the return to the first stop.");
        if self.colours.palette == Palette::Custom {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut lib.name)
                        .desired_width((width - 90.).max(65.))
                        .hint_text("Gradient name")
                        .char_limit(48),
                );
                if ui.button("Save copy").clicked() {
                    lib.save(&self.colours.custom);
                }
            });
        }
        if !lib.message.is_empty() {
            ui.small(&lib.message);
        }
        egui::ComboBox::from_id_salt("vision").selected_text(lib.vision.label()).width(width).show_ui(ui,|ui|{
            for mode in [Vision::Normal,Vision::Protan,Vision::Deutan,Vision::Tritan,Vision::Grey] {
                self.needs_colour |= ui.selectable_value(&mut lib.vision,mode,mode.label()).changed();
            }
        }).response.on_hover_text("Approximate colour-vision preview for the canvas and swatches. Exports retain the original colours.");
        if lib.vision != Vision::Normal {
            ui.small("Preview only · PNG and video use original colours.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gradient_search_and_favourites_survive_relaunch_and_concurrent_edits() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("palette.json");
        let mut a = Browser::load(Some(file.clone()));
        let mut b = Browser::load(Some(file.clone()));
        let stops = [[10, 20, 30], [60, 90, 120]];
        a.name = "Moon Glass".into();
        a.save(&stops);
        a.set_pinned("Moon Glass", true);
        b.set_pinned("Ember", true);
        let mut browser = Browser::load(Some(file.clone()));
        browser.pinned_only = true;
        assert!(browser.matches("Ember", "Studio"));
        assert!(!browser.matches("Ocean", "Studio"));
        browser.search = "GLass".into();
        assert!(browser.matches("Moon Glass", "Saved"));
        assert!(!browser.matches("Ember", "Studio"));
        browser.name = "moon glass".into();
        browser.save(&[[1, 2, 3], [4, 5, 6]]);
        assert_eq!(Library::read(&file).unwrap().named["Moon Glass"], stops);
        std::fs::write(&file, b"invalid").unwrap();
        browser.set_pinned("Ocean", true);
        assert_eq!(std::fs::read(file).unwrap(), b"invalid");
    }

    #[test]
    fn stale_windows_agree_on_the_same_favourite_action() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("palette.json");
        let mut a = Browser::load(Some(file.clone()));
        let mut b = Browser::load(Some(file.clone()));
        for wanted in [true, false] {
            a.set_pinned("Ember", wanted);
            b.set_pinned("Ember", wanted);
            assert!(a.message.is_empty() && b.message.is_empty());
            assert_eq!(Library::read(&file).unwrap().pins.contains("Ember"), wanted);
        }
    }

    #[test]
    fn simulation_never_changes_export_bytes() {
        let original = [255, 0, 0, 255];
        for vision in [Vision::Deutan, Vision::Protan, Vision::Tritan, Vision::Grey] {
            let result = vision.display([1, 1], &original);
            assert_ne!(result.pixels()[0], Color32::RED);
            assert_eq!(result.pixels()[0].a(), 255);
        }
        assert_eq!(
            Vision::Normal.display([1, 1], &original).pixels()[0],
            Color32::RED
        );
    }
}
