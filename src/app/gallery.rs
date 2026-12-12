use crate::formula::FormulaSettings;
use crate::fractal::{self, Backend, ColourSettings, RenderRequest, View};
use eframe::egui;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc,
};

const COUNT: usize = 6;
const WIDTH: usize = 192;
const HEIGHT: usize = 108;

#[derive(Clone)]
pub(super) struct Scene {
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

enum ResultItem {
    Tile(Box<Choice>, egui::ColorImage),
    Finished(Result<(), String>),
}

pub(super) struct Gallery {
    pub open: bool,
    pub status: String,
    seed: u32,
    strength: f64,
    base: Option<Scene>,
    tiles: Vec<Tile>,
    current: Arc<AtomicU64>,
    receiver: Option<mpsc::Receiver<ResultItem>>,
}

impl Default for Gallery {
    fn default() -> Self {
        Self {
            open: false,
            status: String::new(),
            seed: 1234,
            strength: 0.20,
            base: None,
            tiles: Vec::new(),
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

    fn generate(&mut self, ctx: &egui::Context, backend: Backend) {
        let Some(base) = self.base.clone() else {
            return;
        };
        self.tiles.retain(|tile| tile.pinned);
        let generation = self.current.fetch_add(1, Ordering::Relaxed) + 1;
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
                            generation,
                            view: choice.scene.view.clone(),
                            formula: Some(formula.snapshot(&program)),
                            width: WIDTH,
                            height: HEIGHT,
                            max_iterations: 240,
                            samples: 1,
                        };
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
        egui::Window::new("Variation gallery")
            .open(&mut open)
            .default_width(642.0)
            .min_width(430.0)
            .default_height(448.0)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::DragValue::new(&mut self.seed).prefix("Seed "));
                    ui.add(
                        egui::Slider::new(&mut self.strength, 0.01..=1.0)
                            .step_by(0.01)
                            .text("Variation strength"),
                    );
                    if ui.button("Generate").clicked() {
                        self.generate(ctx, backend);
                    }
                    if ui.button("Use live formula as base").clicked() {
                        match live() {
                            Ok(scene) => self.start(ctx, scene, backend),
                            Err(error) => self.status = error,
                        }
                    }
                });
                ui.small("The same base, seed and strength reproduce the same parameter values.");
                if !self.status.is_empty() {
                    ui.small(&self.status);
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let columns = ((ui.available_width() / (WIDTH as f32 + 22.0)).floor() as usize)
                        .clamp(1, 3);
                    for (row, chunk) in self.tiles.chunks_mut(columns).enumerate() {
                        ui.horizontal(|ui| {
                            for (column, tile) in chunk.iter_mut().enumerate() {
                                ui.push_id((row, column), |ui| {
                                    ui.vertical(|ui| {
                                        let description = tile
                                            .choice
                                            .scene
                                            .formula
                                            .parameters
                                            .iter()
                                            .map(|p| format!("{} = {:.5}", p.name, p.value))
                                            .collect::<Vec<_>>()
                                            .join("\n");
                                        ui.image((
                                            tile.thumbnail.id(),
                                            egui::vec2(WIDTH as f32, HEIGHT as f32),
                                        ))
                                        .on_hover_text(description);
                                        ui.small(tile.choice.name());
                                        ui.horizontal(|ui| {
                                            ui.toggle_value(&mut tile.pinned, "Pin");
                                            if ui.button("Use").clicked() {
                                                action =
                                                    Some(GalleryAction::Use(tile.choice.clone()));
                                            }
                                            if ui.button("Save preset").clicked() {
                                                action =
                                                    Some(GalleryAction::Save(tile.choice.clone()));
                                            }
                                        });
                                    });
                                });
                            }
                        });
                    }
                });
            });
        self.open = open;
        if !open {
            self.stop();
        }
        action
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

fn random_unit(state: &mut u64) -> f64 {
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

    #[test]
    fn seed_reproduces_parameters_and_new_seed_changes_them() {
        let base = Scene {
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
