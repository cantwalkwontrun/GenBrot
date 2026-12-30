use super::*;

impl Studio {
    pub(super) fn preset(&mut self, name: &str) {
        self.timeline.clear_selection();
        self.formula.enabled = false;
        self.timeline.preview = false;
        self.timeline.pause();
        self.view = match name {
            "Seahorse valley" => View {
                lens: Default::default(),
                re: Fixed::parse("-0.743643887037151").unwrap(),
                im: Fixed::parse("0.131825904205330").unwrap(),
                zoom: 3.0,
            },
            "Elephant valley" => View {
                lens: Default::default(),
                re: Fixed::parse("0.282").unwrap(),
                im: Fixed::parse("0.01").unwrap(),
                zoom: 1.2,
            },
            _ => View::default(),
        };
        self.iterations = if self.view.zoom > 20.0 { 30_000 } else { 600 };
        self.reset_pan_sliders();
        self.needs_render = true;
        self.sync_coordinates_if_clean();
    }

    pub(super) fn select_upstream_preset(&mut self, index: usize) {
        self.timeline.clear_selection();
        self.formula.enabled = false;
        self.timeline.preview = false;
        self.timeline.pause();
        self.view = upstream_preset(index);
        self.iterations = UPSTREAM_ITERATIONS[index];
        self.reset_pan_sliders();
        self.needs_render = true;
        self.sync_coordinates_if_clean();
    }
    pub(super) fn save_user_preset(&mut self) {
        let (real, imaginary) = if self.coordinate_dirty {
            if !self.coordinates_resolved() {
                return;
            }
            match self.parse_coordinate_inputs() {
                Ok((re, im)) => (re.storage_decimal(), im.storage_decimal()),
                Err(e) => {
                    self.coordinate_error = Some(e.into());
                    return;
                }
            }
        } else {
            (
                self.view.re.storage_decimal(),
                self.view.im.storage_decimal(),
            )
        };
        if self.preset_load_failed || !self.formula.can_render() {
            return;
        }
        let name = self.preset_name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            self.preset_error = Some("Choose a name of 1–80 characters.".into());
            return;
        }
        if self
            .user_presets
            .iter()
            .any(|preset| preset.name.eq_ignore_ascii_case(name))
        {
            self.preset_error =
                Some("That name already exists. Choose another or delete the old preset.".into());
            return;
        }
        let tracks = self.timeline.tracks.active(self.formula.parameters());
        let v = &self.video_options;
        let camera_move = self.include_move.then(|| presets::CameraMove {
            colour_speed: Some(v.colour_speed),
            start: self.video_start.as_ref().map(SavedView::from),
            end: self.video_end.as_ref().map(SavedView::from),
            zoom_change: v.zoom_change,
            smooth: v.smooth_camera,
            focal: v.focal_path,
            ping_pong: v.ping_pong,
            repeats: v.repeat_count,
            blend: v.blend_frames,
        });
        let timeline = (camera_move.is_some() || !tracks.is_empty() || self.colours.has_motion())
            .then_some(SavedTimeline {
                fps: self.video_options.fps,
                seconds: self.video_options.seconds,
                tracks,
            });
        let preset = UserPreset {
            camera_move,
            name: name.to_owned(),
            real,
            imaginary,
            zoom: self.view.zoom,
            iterations: self.iterations,
            samples: self.samples,
            quality: self.quality,
            colours: self.colours.clone(),
            animation_speed: self.animation_speed,
            formula: self.formula.saved(),
            timeline,
        };
        let Some(path) = &self.preset_store else {
            return;
        };
        match presets::change(path, presets::Change::Add(&preset)) {
            Ok(updated) => {
                if self.coordinate_dirty {
                    self.apply_coordinate_inputs();
                }
                self.user_presets = updated;
                self.selected_preset = Some(self.user_presets.len() - 1);
                self.preset_error = None;
                self.preset_name.clear();
            }
            Err(error) => self.preset_error = Some(format!("Could not save preset: {error}")),
        }
    }

    pub(super) fn load_user_preset(&mut self, index: usize) {
        if self.confirm_change(Departure::Preset(index)) {
            self.apply_user_preset(index);
        }
    }

    pub(super) fn apply_user_preset(&mut self, index: usize) {
        if let Some(preset) = self.user_presets.get(index).cloned() {
            match preset.view() {
                Ok(view) => {
                    self.timeline.pause();
                    self.view = view;
                    self.follow_path = false;
                    self.video_start = None;
                    self.video_end = None;
                    self.video_options.zoom_change = 0.;
                    if let Some(m) = preset.camera_move {
                        self.video_start = m.start.and_then(|v| v.view().ok());
                        self.video_end = m.end.and_then(|v| v.view().ok());
                        let v = &mut self.video_options;
                        if let Some(speed) = m.colour_speed {
                            v.colour_speed = speed;
                        }
                        v.zoom_change = m.zoom_change;
                        v.smooth_camera = m.smooth;
                        v.focal_path = m.focal;
                        v.ping_pong = m.ping_pong;
                        v.repeat_count = m.repeats;
                        self.video_options.blend_frames = m.blend;
                    } else {
                        self.video_options.blend_frames = 0;
                    }
                    self.formula.load(preset.formula);
                    self.timeline = TimelineEditor::default();
                    if let Some(timeline) = preset.timeline {
                        self.video_options.fps = timeline.fps;
                        self.video_options.seconds = timeline.seconds;
                        self.timeline.set_repeats(&self.video_options);
                        self.timeline.tracks = timeline.tracks;
                        self.timeline.open = true;
                    }
                    self.iterations = preset.iterations;
                    self.samples = preset.samples;
                    self.quality = preset.quality;
                    self.colours = preset.colours;
                    self.colour_motion = 0.0;
                    self.animation_speed = preset.animation_speed;
                    self.selected_colour_stop = 0;
                    self.reset_pan_sliders();
                    self.sync_coordinates();
                    self.needs_render = true;
                    self.needs_colour = true;
                    self.preset_error = None;
                }
                Err(error) => self.preset_error = Some(error),
            }
        }
    }

    pub(super) fn delete_user_preset(&mut self, index: usize) {
        if self.preset_load_failed || index >= self.user_presets.len() {
            return;
        }
        let preset = &self.user_presets[index];
        let Some(path) = &self.preset_store else {
            return;
        };
        match presets::change(path, presets::Change::Delete(preset)) {
            Ok(updated) => {
                self.user_presets = updated;
                self.selected_preset = None;
                self.preset_error = None;
            }
            Err(error) => self.preset_error = Some(format!("Could not remove preset: {error}")),
        }
    }
    pub(super) fn preset_controls(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("Save your view, formula, colours and keyframes locally.")
                .size(11.0)
                .color(TEXT_DIM),
        );
        ui.checkbox(&mut self.include_move,"Include camera move").on_hover_text("Store captures, zoom path, repeats and loop settings. Camera effects and keys are always saved. Save project for full export settings.");
        if self.include_move {
            let v = &self.video_options;
            ui.small(format!(
                "{} plays · {} frames · {:.3} s total",
                v.repeat_count,
                v.output_frames(),
                v.output_seconds()
            ));
        }
        ui.add(
            egui::TextEdit::singleline(&mut self.preset_name)
                .hint_text("Name your preset")
                .desired_width(f32::INFINITY),
        );
        if ui
            .add_enabled(
                !self.preset_load_failed && self.formula.can_render(),
                egui::Button::new("Save current preset"),
            )
            .clicked()
        {
            self.save_user_preset();
        }
        if !self.user_presets.is_empty() {
            let selected = self
                .selected_preset
                .and_then(|i| self.user_presets.get(i))
                .map_or("Choose a saved preset", |p| p.name.as_str());
            egui::ComboBox::from_id_salt("user_presets")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for (index, preset) in self.user_presets.iter().enumerate() {
                        ui.selectable_value(&mut self.selected_preset, Some(index), &preset.name);
                    }
                });
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(self.selected_preset.is_some(), egui::Button::new("Load"))
                    .clicked()
                    && let Some(index) = self.selected_preset
                {
                    ui.close();
                    self.load_user_preset(index);
                }
                if ui
                    .add_enabled(
                        self.selected_preset.is_some() && !self.preset_load_failed,
                        egui::Button::new("Delete"),
                    )
                    .clicked()
                    && let Some(index) = self.selected_preset
                {
                    ui.close();
                    self.confirm_change(Departure::DeletePreset(index));
                }
            });
        }
        if let Some(error) = &self.preset_error {
            ui.colored_label(Color32::LIGHT_RED, error);
        }
    }
}
