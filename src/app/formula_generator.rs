use super::formula_editor::parameter_slider;
use crate::formula::{FormulaSettings, Parameter};
use eframe::egui;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Plane {
    Parameter,
    Julia,
}

impl Plane {
    fn label(self) -> &'static str {
        match self {
            Self::Parameter => "Mandelbrot style",
            Self::Julia => "Julia style",
        }
    }

    fn explanation(self) -> &'static str {
        match self {
            Self::Parameter => {
                "Start at zero for every pixel and add that pixel's coordinate after each step."
            }
            Self::Julia => {
                "Start at the pixel's coordinate and add the same complex number at every pixel."
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transform {
    Standard,
    Conjugate,
    Fold,
}

impl Transform {
    fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Conjugate => "Mirror imaginary part",
            Self::Fold => "Fold both axes",
        }
    }

    fn expression(self) -> &'static str {
        match self {
            Self::Standard => "z",
            Self::Conjugate => "conj(z)",
            Self::Fold => "absxy(z)",
        }
    }

    fn explanation(self) -> &'static str {
        match self {
            Self::Standard => "Raise z to the chosen power.",
            Self::Conjugate => {
                "Flip the sign of the imaginary part before raising to a power. This gives the Tricorn for power 2 in the parameter plane."
            }
            Self::Fold => {
                "Make both parts positive before raising to a power. This gives the Burning Ship for power 2 in the parameter plane."
            }
        }
    }
}

pub(super) struct FormulaGenerator {
    plane: Plane,
    transform: Transform,
    power: f64,
    real: f64,
    imaginary: f64,
    use_feedback: bool,
    feedback: f64,
}

impl Default for FormulaGenerator {
    fn default() -> Self {
        Self {
            plane: Plane::Julia,
            transform: Transform::Standard,
            power: 2.0,
            real: -0.123,
            imaginary: 0.745,
            use_feedback: false,
            feedback: -0.35,
        }
    }
}

impl FormulaGenerator {
    pub fn show(&mut self, ui: &mut egui::Ui) -> Option<FormulaSettings> {
        egui::ComboBox::from_id_salt("generator_plane")
            .selected_text(self.plane.label())
            .show_ui(ui, |ui| {
                for plane in [Plane::Parameter, Plane::Julia] {
                    ui.selectable_value(&mut self.plane, plane, plane.label())
                        .on_hover_text(plane.explanation());
                }
            });
        egui::ComboBox::from_id_salt("generator_transform")
            .selected_text(self.transform.label())
            .show_ui(ui, |ui| {
                for transform in [Transform::Standard, Transform::Conjugate, Transform::Fold] {
                    ui.selectable_value(&mut self.transform, transform, transform.label())
                        .on_hover_text(transform.explanation());
                }
            });
        ui.label("Power").on_hover_text(
            "Choose how strongly each step stretches and turns z. A power of 2 squares it.",
        );
        ui.add(parameter_slider(&mut self.power, 2.0, 8.0).step_by(1.0));
        if self.plane == Plane::Julia {
            ui.label("Constant · real part")
                .on_hover_text("The horizontal part of the complex number added at every step.");
            ui.add(parameter_slider(&mut self.real, -2.0, 2.0));
            ui.label("Constant · imaginary part")
                .on_hover_text("The vertical part of the complex number added at every step.");
            ui.add(parameter_slider(&mut self.imaginary, -2.0, 2.0));
        }
        ui.checkbox(&mut self.use_feedback, "Use the previous value")
            .on_hover_text("Add a fraction of the previous step to the next step. This gives the orbit a memory.");
        if self.use_feedback {
            ui.label("Feedback");
            ui.add(parameter_slider(&mut self.feedback, -1.0, 1.0));
        }
        ui.button("Generate formula")
            .on_hover_text(
                "Fill the editor with the generated expressions and preview them on the canvas.",
            )
            .clicked()
            .then(|| self.settings())
    }

    fn settings(&self) -> FormulaSettings {
        let mut parameters = vec![parameter("power", self.power, 2.0, 8.0)];
        let (seed, offset) = match self.plane {
            Plane::Parameter => ("0", "c"),
            Plane::Julia => {
                parameters.push(parameter("a", self.real, -2.0, 2.0));
                parameters.push(parameter("b", self.imaginary, -2.0, 2.0));
                ("c", "complex(a, b)")
            }
        };
        let mut recurrence = format!("{}^power + {offset}", self.transform.expression());
        if self.use_feedback {
            parameters.push(parameter("feedback", self.feedback, -1.0, 1.0));
            recurrence.push_str(" + feedback*prev");
        }
        FormulaSettings {
            seed: seed.into(),
            recurrence,
            escape_radius: 4.0,
            parameters,
        }
    }
}

fn parameter(name: &str, value: f64, min: f64, max: f64) -> Parameter {
    Parameter {
        name: name.into(),
        value,
        min,
        max,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generator_binds_controls_in_each_plane() {
        for plane in [Plane::Parameter, Plane::Julia] {
            for transform in [Transform::Standard, Transform::Conjugate, Transform::Fold] {
                let generator = FormulaGenerator {
                    plane,
                    transform,
                    power: 5.0,
                    use_feedback: true,
                    ..Default::default()
                };
                let mut settings = generator.settings();
                let program = settings.compile().unwrap();
                let rendered_formula = settings.snapshot(&program);
                let count = if plane == Plane::Julia { 4 } else { 2 };
                assert_eq!(settings.parameters.len(), count);
                let power = rendered_formula.parameter_index("power").unwrap();
                assert_eq!(rendered_formula.parameter(power), Some(5.0));
                assert!(rendered_formula.parameter_index("feedback").is_some());
            }
        }
    }
}
