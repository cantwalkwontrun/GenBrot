use super::*;

impl Studio {
    pub(super) fn zoom_limit(&self) -> f64 {
        if self.formula.enabled {
            MAX_FORMULA_ZOOM
        } else {
            MAX_ZOOM
        }
    }

    pub(super) fn clear_incompatible_captures(&mut self) {
        if self
            .video_start
            .iter()
            .chain(&self.video_end)
            .any(|v| v.zoom > self.zoom_limit())
        {
            let limit = self.zoom_limit();
            self.video_start = self.video_start.take().filter(|v| v.zoom <= limit);
            self.video_end = self.video_end.take().filter(|v| v.zoom <= limit);
            self.project_files.status =
                "Incompatible camera captures cleared. Undo restores them.".into();
        }
    }
    pub(super) fn formula_controls(&mut self, ui: &mut egui::Ui) {
        let enabled = self.formula.enabled;
        let changes = self.formula.show(ui);
        if !enabled && self.formula.enabled {
            self.clear_incompatible_captures();
        }
        if let Some(settings) = changes.replacement {
            self.replace_formula(settings, None);
            return;
        }
        if self.formula.enabled && !self.timeline.tracks.is_empty() {
            let pos = self.timeline.preview_position(self.video_timing());
            for parameter in self.formula.parameters() {
                if let Some(value) = self
                    .timeline
                    .tracks
                    .track(&parameter.name)
                    .and_then(|track| track.sample(pos))
                {
                    ui.colored_label(
                        self.appearance.theme.accent(),
                        format!("◆ {}   ·   frame value {value:.12}", parameter.name),
                    )
                    .on_hover_text("Keyframes override this live slider in preview and export.");
                }
            }
            if ui.button("Remap keyframes…").clicked() {
                self.map_current();
            }
        }
        if changes.reset_view {
            self.timeline.preview = false;
            self.timeline.pause();
            self.view = View {
                re: Fixed::zero(),
                ..View::default()
            };
            self.reset_pan_sliders();
            self.sync_coordinates_if_clean();
        } else if self.view.zoom > self.zoom_limit() {
            self.view.zoom = self.zoom_limit();
            self.reset_pan_sliders();
        }
        if changes.render {
            self.timeline.clear_selection();
            self.needs_render = true;
            if !self.formula.can_render() {
                self.timeline.pause();
                self.generation.fetch_add(1, Ordering::Relaxed);
                self.rendering = false;
            }
        }
    }

    pub(super) fn gallery_scene(&self) -> Result<GalleryScene, String> {
        let (formula, view) = if self.formula.enabled {
            self.formula.active().map_err(str::to_owned)?;
            (self.formula.draft(), self.view.clone())
        } else {
            (
                JULIA.settings(),
                View {
                    re: Fixed::zero(),
                    ..View::default()
                },
            )
        };
        let mut colours = self.colours.clone();
        colours.phase = (colours.phase + self.colour_motion).rem_euclid(1.0);
        Ok(GalleryScene {
            timing: self.video_timing(),
            formula,
            view,
            colours,
        })
    }

    pub(super) fn apply_gallery_choice(&mut self, choice: GalleryChoice) {
        self.replace_formula(choice.scene.formula.clone(), Some(choice));
    }

    pub(super) fn use_gallery_scene(&mut self, choice: GalleryChoice) {
        self.timeline.clear_selection();
        self.formula.load(Some(choice.scene.formula));
        self.view = choice.scene.view;
        // A gallery can stay open across edits. A tile owns the palette,
        // but must never roll the project's motion or effects back in time.
        let mut colours = choice.scene.colours;
        colours.camera = std::mem::take(&mut self.colours.camera);
        colours.effects = std::mem::take(&mut self.colours.effects);
        self.colours = colours;
        self.clear_incompatible_captures();
        self.selected_colour_stop = 0;
        self.colour_motion = 0.0;
        self.timeline.pause();
        self.timeline.preview = false;
        self.reset_pan_sliders();
        self.sync_coordinates_if_clean();
        self.needs_render = true;
        self.needs_colour = true;
    }

    pub(super) fn save_gallery_choice(&mut self, choice: GalleryChoice) {
        let base_name = choice.name();
        let mut name = base_name.clone();
        let mut suffix = 1;
        while self
            .user_presets
            .iter()
            .any(|preset| preset.name.eq_ignore_ascii_case(&name))
        {
            suffix += 1;
            name = format!("{base_name} ({suffix})");
        }
        let result = (|| {
            let path = self
                .preset_store
                .as_ref()
                .ok_or("No local settings folder is available.")?;
            if self.preset_load_failed {
                return Err(self
                    .preset_error
                    .clone()
                    .unwrap_or_else(|| "Presets could not be loaded.".into()));
            }
            let motion = choice.scene.colours.has_motion();
            let preset = UserPreset {
                camera_move: None,
                name: name.clone(),
                real: choice.scene.view.re.storage_decimal(),
                imaginary: choice.scene.view.im.storage_decimal(),
                zoom: choice.scene.view.zoom,
                iterations: self.iterations,
                samples: self.samples,
                quality: self.quality,
                colours: choice.scene.colours,
                animation_speed: self.animation_speed,
                formula: Some(choice.scene.formula),
                timeline: motion.then_some(SavedTimeline {
                    fps: choice.scene.timing.fps,
                    seconds: choice.scene.timing.seconds,
                    tracks: Default::default(),
                }),
            };
            let updated = presets::change(path, presets::Change::Add(&preset))?;
            self.selected_preset = Some(updated.len() - 1);
            self.user_presets = updated;
            self.preset_error = None;
            Ok(())
        })();
        self.gallery.action_status = match result {
            Ok(()) => format!("Saved {name} to My saved presets."),
            Err(error) => format!("Could not save preset: {error}"),
        };
    }
}
