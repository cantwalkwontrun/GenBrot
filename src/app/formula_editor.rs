use super::formula_generator::FormulaGenerator;
use crate::formula::{
    ESCAPE_RADIUS, EXAMPLES, Formula, FormulaSettings, MAX_EXPRESSION_BYTES, PARAMETER_LIMIT,
    Parameter, Program, QUADRATIC,
};
use eframe::egui::{self, Color32, RichText};
use std::sync::Arc;

pub(super) struct FormulaEditor {
    pub enabled: bool,
    settings: FormulaSettings,
    program: Result<Arc<Program>, String>,
    generator: FormulaGenerator,
}

#[derive(Default)]
pub(super) struct EditorChanges {
    pub render: bool,
    pub reset_view: bool,
    pub replacement: Option<FormulaSettings>,
}

impl Default for FormulaEditor {
    fn default() -> Self {
        let mut settings = QUADRATIC.settings();
        let program = settings.compile();
        Self {
            enabled: false,
            settings,
            program,
            generator: FormulaGenerator::default(),
        }
    }
}

impl FormulaEditor {
    pub fn can_render(&self) -> bool {
        !self.enabled || self.program.is_ok()
    }

    pub fn active(&self) -> Result<Option<Formula>, &str> {
        if self.enabled {
            let program = self.program.as_ref().map_err(String::as_str)?;
            Ok(Some(self.settings.snapshot(program)))
        } else {
            Ok(None)
        }
    }

    pub fn saved(&self) -> Option<FormulaSettings> {
        self.enabled.then(|| self.settings.clone())
    }

    pub fn draft(&self) -> FormulaSettings {
        self.settings.clone()
    }

    pub fn restore(&mut self, draft: FormulaSettings, enabled: bool) {
        self.load(Some(draft));
        self.enabled = enabled;
    }

    pub fn load(&mut self, settings: Option<FormulaSettings>) {
        self.enabled = settings.is_some();
        if let Some(mut settings) = settings {
            self.program = settings.compile();
            self.settings = settings;
        }
    }

    pub fn parameters(&self) -> &[Parameter] {
        if self.enabled && self.program.is_ok() {
            &self.settings.parameters
        } else {
            &[]
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) -> EditorChanges {
        let mut changes = EditorChanges {
            render: ui
                .checkbox(&mut self.enabled, "Use custom formula")
                .changed(),
            ..Default::default()
        };
        if !self.enabled {
            return changes;
        }

        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("formula_examples")
                .selected_text("Load example")
                .show_ui(ui, |ui| {
                    for example in &EXAMPLES {
                        if ui.selectable_label(false, example.name)
                            .on_hover_text(example.explanation)
                            .clicked()
                        {
                            changes.replacement = Some(example.settings());
                            changes.reset_view = true;
                            changes.render = true;
                        }
                    }
                });
            if ui.button("Reset view").clicked() {
                changes.reset_view = true;
                changes.render = true;
            }
            ui.menu_button("Math help", |ui| {
                ui.set_max_width(330.0);
                ui.label("Think of each pixel as a point on a map. Its horizontal coordinate is the real part and its vertical coordinate is the imaginary part. The formula calls that point c.");
                ui.label("Initial z puts a moving point somewhere on that map. Next z tells it where to go. The app repeats that rule and counts how many steps it takes to cross the escape radius.");
                ui.label("Quick and slow escapes get different colours. Pixels that stay inside the radius for all the chosen iterations use the interior colour.");
                ui.label("Mandelbrot starts at zero and uses a different c at each pixel. Julia starts at the pixel and uses the same added number everywhere.");
            }).response.on_hover_text("Learn what c, z and the escape radius mean.");
        });

        let mut generated = None;
        egui::CollapsingHeader::new("Formula generator").show(ui, |ui| {
            generated = self.generator.show(ui);
        });
        if let Some(settings) = generated {
            changes.replacement = Some(settings);
            changes.reset_view = true;
            changes.render = true;
        }

        let seed_changed = expression_field(
            ui,
            "Initial z",
            "The starting point for each pixel. Use 0 for Mandelbrot or c for Julia.",
            &mut self.settings.seed,
            1,
        );
        let recurrence_changed = expression_field(
            ui,
            "Next z",
            "A rule for the next step. For example, z^2 + c squares the moving point and adds the pixel coordinate.",
            &mut self.settings.recurrence,
            2,
        );
        if seed_changed || recurrence_changed {
            self.program = self.settings.compile();
            changes.render = true;
        }

        egui::CollapsingHeader::new("Formula syntax").show(ui, |ui| {
            ui.label("c is the pixel coordinate, z is the current value, prev is the previous value, and n is the iteration starting at 0. In Initial z, z and prev are zero.");
            ui.label("Use +  -  *  /  ^ with parentheses. Constants are i, pi and e. Type 0.2*i or complex(0, 0.2) for an imaginary value.");
            ui.label("Call abs, absxy, arg, conj, re, im, sin, cos, exp, log, sqrt or complex(real, imaginary).");
            ui.label("Other names create real sliders. Use two sliders with complex(a, b) for a complex parameter.");
        });

        if let Err(message) = &self.program {
            ui.colored_label(Color32::LIGHT_RED, message);
            return changes;
        }

        ui.label("Escape radius").on_hover_text(
            "How far the moving point must travel from zero before that pixel counts as escaped.",
        );
        changes.render |= ui
            .add(
                egui::Slider::new(&mut self.settings.escape_radius, ESCAPE_RADIUS)
                    .logarithmic(true),
            )
            .on_hover_text("Colour a pixel when the magnitude of z crosses this value.")
            .changed();
        for parameter in &mut self.settings.parameters {
            ui.label(RichText::new(&parameter.name).monospace());
            changes.render |= ui
                .add(parameter_slider(
                    &mut parameter.value,
                    parameter.min,
                    parameter.max,
                ))
                .changed();
        }

        if !self.settings.parameters.is_empty() {
            egui::CollapsingHeader::new("Slider ranges").show(ui, |ui| {
                for parameter in &mut self.settings.parameters {
                    ui.label(RichText::new(&parameter.name).monospace());
                    ui.horizontal(|ui| {
                        let min_changed = ui
                            .add(
                                egui::DragValue::new(&mut parameter.min)
                                    .range(-PARAMETER_LIMIT..=parameter.max.next_down())
                                    .speed(0.01)
                                    .prefix("Min "),
                            )
                            .changed();
                        let max_changed = ui
                            .add(
                                egui::DragValue::new(&mut parameter.max)
                                    .range(parameter.min.next_up()..=PARAMETER_LIMIT)
                                    .speed(0.01)
                                    .prefix("Max "),
                            )
                            .changed();
                        if min_changed || max_changed {
                            let clamped = parameter.value.clamp(parameter.min, parameter.max);
                            changes.render |= clamped != parameter.value;
                            parameter.value = clamped;
                        }
                    });
                }
            });
        }
        ui.small("CPU uses double precision. GPU uses single precision. For sensitive formulas choose CPU. Zoom limit 10^10.");
        changes
    }
}

pub(super) fn parameter_slider(value: &mut f64, min: f64, max: f64) -> egui::Slider<'_> {
    egui::Slider::new(value, min..=max)
        .max_decimals(12)
        .clamping(egui::SliderClamping::Edits)
}

fn expression_field(
    ui: &mut egui::Ui,
    label: &str,
    help: &str,
    expression: &mut String,
    rows: usize,
) -> bool {
    ui.label(label).on_hover_text(help);
    ui.add(
        egui::TextEdit::multiline(expression)
            .id_salt(label)
            .font(egui::TextStyle::Monospace)
            .char_limit(MAX_EXPRESSION_BYTES)
            .desired_rows(rows)
            .desired_width(ui.available_width()),
    )
    .changed()
}
