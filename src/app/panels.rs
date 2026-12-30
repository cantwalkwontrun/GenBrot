use super::*;

impl Studio {
    pub(super) fn precision_hint(&self, ui: &mut egui::Ui, export: bool) {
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

    pub(super) fn processor_controls(&mut self, ui: &mut egui::Ui) {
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

    pub(super) fn freeze_phase(&mut self) {
        self.colours.phase = (self.colours.phase + self.colour_motion).rem_euclid(1.0);
        self.colour_motion = 0.0;
        self.needs_colour = true;
    }
    pub(super) fn sidebar(&mut self, ui: &mut egui::Ui, right_visible: bool) {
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

    pub(super) fn explore(&mut self, ui: &mut egui::Ui) {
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

    pub(super) fn inspector(&mut self, ui: &mut egui::Ui) {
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
}
