use super::*;

impl Studio {
    pub(super) fn coordinate_text(value: &Fixed) -> String {
        let display = value.decimal(225);
        let short = display.trim_end_matches('0').trim_end_matches('.');
        if Fixed::parse(short).as_ref() == Ok(value) {
            short.to_owned()
        } else {
            value.storage_decimal()
        }
    }

    pub(super) fn sync_coordinates(&mut self) {
        self.coordinate_re = Self::coordinate_text(&self.view.re);
        self.coordinate_im = Self::coordinate_text(&self.view.im);
        self.coordinate_error = None;
        self.coordinate_dirty = false;
        self.coordinate_conflict = false;
    }

    pub(super) fn sync_coordinates_if_clean(&mut self) {
        if !self.coordinate_dirty {
            self.sync_coordinates();
        } else {
            self.coordinate_conflict = true;
        }
    }

    pub(super) fn parse_coordinate_inputs(&self) -> Result<(Fixed, Fixed), &'static str> {
        let re = Fixed::parse(&self.coordinate_re)?;
        let im = Fixed::parse(&self.coordinate_im)?;
        if re.to_f64().abs() < 1_000_000.0 && im.to_f64().abs() < 1_000_000.0 {
            Ok((re, im))
        } else {
            Err("Coordinates must be within ±1,000,000.")
        }
    }

    pub(super) fn coordinates_resolved(&mut self) -> bool {
        if self.coordinate_conflict {
            let message = "The view changed after a coordinate edit. In Precise coordinates, choose Apply or Use current.";
            self.coordinate_error = Some(message.into());
            self.project_files.status = message.into();
            return false;
        }
        true
    }

    pub(super) fn apply_coordinate_inputs(&mut self) -> bool {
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

    pub(super) fn drag_coordinate(&mut self, real: bool, delta_points: f64) {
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
    pub(super) fn pan_offsets(&self) -> [f64; 2] {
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

    pub(super) fn pan_control(&mut self, ui: &mut egui::Ui, horizontal: bool) {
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

    pub(super) fn set_pan_offsets(&mut self, horizontal: f64, vertical: f64) {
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

    pub(super) fn pan_by(&mut self, horizontal: f64, vertical: f64) -> bool {
        let span = self.view.span();
        let [x, y] = self.colours.camera.lens(None).map(horizontal, vertical);
        self.translate_live(x * span, y * span)
    }

    pub(super) fn reset_pan_sliders(&mut self) {
        self.pan_centre = None;
        self.pan_drag = None;
    }
    pub(super) fn coordinate_row(&mut self, ui: &mut egui::Ui, real: bool) -> egui::Response {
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

    pub(super) fn coordinate_controls(&mut self, ui: &mut egui::Ui) {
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
}
