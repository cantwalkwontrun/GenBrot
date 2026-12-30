use super::*;

impl Studio {
    fn preview_video_settings(&self) -> (Timing, [u32; 2], f64, bool, u32, usize, bool) {
        let options = &self.video_options;
        let detail = if self.video_follow_live {
            (self.iterations, self.samples)
        } else {
            (options.iterations, options.samples)
        };
        (
            self.video_timing(),
            [options.width, options.height],
            options.zoom_change,
            options.smooth_camera,
            detail.0,
            detail.1,
            options.ping_pong,
        )
    }

    pub(super) fn video_controls(&mut self, ui: &mut egui::Ui) {
        let previous_settings = self.preview_video_settings();
        let previous_colour_speed = self.video_options.colour_speed;
        let previous_blend = self.video_options.active_blend();
        let camera_changed = self.camera_export_controls(ui);
        ui.add_space(6.0);
        ui.label("Forward duration (seconds)");
        let options = &mut self.video_options;
        let step = 1.0 / f64::from(options.fps);
        let duration_changed = ui
            .add(
                egui::Slider::new(&mut options.seconds, step..=f64::from(MAX_SECONDS))
                    .clamping(egui::SliderClamping::Edits)
                    .step_by(step)
                    .max_decimals(4),
            )
            .changed();
        ui.label("Frames per second");
        let fps_changed = ui
            .add(egui::Slider::new(&mut options.fps, 1..=MAX_FPS))
            .changed();
        if duration_changed || fps_changed {
            let frames = options.timing().frames();
            self.video_options
                .set_forward_frames(frames.max(self.active_minimum()));
        }
        self.repeat_controls(ui);
        if duration_changed
            || fps_changed
            || camera_changed
            || previous_settings != self.preview_video_settings()
            || previous_blend != self.video_options.active_blend()
        {
            self.fit_automation();
        }
        self.timeline.set_repeats(&self.video_options);
        self.camera_summary(ui);
        self.resolution_controls(ui);
        self.encoder_controls(ui);
        self.export_actions(ui);
        if self.timeline.preview {
            self.needs_render |= camera_changed
                || previous_blend != self.video_options.active_blend()
                || previous_settings != self.preview_video_settings();
            self.needs_colour |= previous_colour_speed != self.video_options.colour_speed;
        }
        if previous_settings.0 != self.video_timing() {
            self.timeline.retime(self.video_timing());
        }
    }

    fn camera_export_controls(&mut self, ui: &mut egui::Ui) -> bool {
        let mut camera_changed = false;
        ui.label(
            RichText::new("Animate a view or a captured camera path, then encode it as MP4.")
                .size(11.0)
                .color(TEXT_DIM),
        );
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!self.timeline.preview, egui::Button::new("Capture start"))
                .on_disabled_hover_text("Return to the live view to capture a camera position.")
                .clicked()
                && (!self.coordinate_dirty || self.apply_coordinate_inputs())
            {
                self.video_start = Some(self.view.clone());
                camera_changed = true;
            }
            if ui
                .add_enabled(!self.timeline.preview, egui::Button::new("Capture end"))
                .on_disabled_hover_text("Return to the live view to capture a camera position.")
                .clicked()
                && (!self.coordinate_dirty || self.apply_coordinate_inputs())
            {
                self.video_end = Some(self.view.clone());
                camera_changed = true;
            }
        });
        let start = self
            .video_start
            .as_ref()
            .map_or("current view".to_owned(), |v| format!("10^{:.2}", v.zoom));
        let end = self
            .video_end
            .as_ref()
            .map_or("zoom slider".to_owned(), |v| format!("10^{:.2}", v.zoom));
        ui.label(
            RichText::new(format!("Start: {start}  ·  End: {end}"))
                .size(11.0)
                .color(TEXT_DIM),
        );
        ui.horizontal(|ui| {
            if ui.button("Clear start").clicked() {
                camera_changed |= self.video_start.take().is_some();
            }
            if ui.button("Clear end").clicked() {
                camera_changed |= self.video_end.take().is_some();
            }
        });
        self.reconcile_links();
        self.path_controls(ui);
        ui.label("Zoom change (log10)");
        ui.add_enabled(
            self.video_end.is_none(),
            egui::Slider::new(&mut self.video_options.zoom_change, -200.0..=200.0),
        )
        .on_hover_text(
            "When no end view is captured, this changes the log10 zoom from the starting view.",
        );
        ui.checkbox(
            &mut self.video_options.smooth_camera,
            "Ease camera movement",
        );
        camera_changed |= ui.checkbox(&mut self.video_options.focal_path,"Follow zoom towards target")
            .on_hover_text("Pan more while the frame is wide. This avoids a sudden jump near a deep target. Turn off for the original straight interpolation.").changed();
        ui.label("Colour speed (cycles / second)");
        ui.add(
            egui::Slider::new(&mut self.video_options.colour_speed, -1.0..=1.0)
                .clamping(egui::SliderClamping::Edits)
                .step_by(0.005),
        )
        .on_hover_text("Palette cycles per second; negative values reverse the direction.");
        if ui.button("Open animation timeline").clicked() {
            self.timeline.open = true;
        }
        camera_changed
    }

    fn resolution_controls(&mut self, ui: &mut egui::Ui) {
        ui.label("Resolution");
        ui.horizontal_wrapped(|ui| {
            for (name, width, height) in [
                ("720p", 1280, 720),
                ("1080p", 1920, 1080),
                ("4K", 3840, 2160),
                ("8K", 7680, 4320),
            ] {
                let options = &mut self.video_options;
                if ui
                    .selectable_label((options.width, options.height) == (width, height), name)
                    .on_hover_text(format!("{width} × {height}"))
                    .clicked()
                {
                    (options.width, options.height) = (width, height);
                }
            }
        });
        ui.label("Width (pixels)");
        ui.add(
            egui::Slider::new(&mut self.video_options.width, 64..=video::MAX_WIDTH).step_by(2.0),
        );
        ui.label("Height (pixels)");
        ui.add(
            egui::Slider::new(&mut self.video_options.height, 64..=video::MAX_HEIGHT).step_by(2.0),
        );
        ui.checkbox(
            &mut self.video_follow_live,
            "Match live iterations and antialiasing",
        );
        if self.video_follow_live {
            self.video_options.iterations = self.iterations;
            self.video_options.samples = self.samples;
        }
        ui.label("Iterations");
        ui.add_enabled(
            !self.video_follow_live,
            egui::Slider::new(&mut self.video_options.iterations, 32..=500_000).logarithmic(true),
        );
        ui.label("Antialiasing samples per axis");
        ui.add_enabled(
            !self.video_follow_live,
            egui::Slider::new(&mut self.video_options.samples, 1..=8),
        );
        ui.small(format!("Up to 8 × 8 at 8K · {} MiB shared sample budget",fractal::SAMPLE_BYTES >> 20))
            .on_hover_text("Large frames render in strips. 8 × 8 calculates 64 samples per pixel. Colour buffers and FFmpeg use additional memory.");
        if ui.button("Copy live detail settings").clicked() {
            self.video_options.iterations = self.iterations;
            self.video_options.samples = self.samples;
            self.video_options.colour_speed = self.animation_speed;
        }
    }

    fn encoder_controls(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        egui::ComboBox::from_id_salt("video_encoder")
            .selected_text(self.video_options.encoder.name())
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut self.video_options.encoder,
                    Encoder::Software,
                    Encoder::Software.name(),
                );
                ui.selectable_value(
                    &mut self.video_options.encoder,
                    Encoder::Nvidia,
                    Encoder::Nvidia.name(),
                );
                ui.selectable_value(
                    &mut self.video_options.encoder,
                    Encoder::Hevc,
                    Encoder::Hevc.name(),
                );
            });
        if self.video_options.encoder != Encoder::Software {
            ui.small("Preflight checks this resolution. Software H.264 requires your approval if hardware fails.");
        }
        ui.small(video::memory_estimate(&self.video_options));
        ui.label("Quality: lower is better (NVIDIA 0 = auto)");
        ui.add(egui::Slider::new(&mut self.video_options.quality, 0..=51));
        ui.label("Encoder detail");
        ui.add(egui::Slider::new(
            &mut self.video_options.encoding_speed,
            1..=5,
        ))
        .on_hover_text("Higher settings generally compress better but take longer.");
        ui.label(
            RichText::new("FFmpeg executable")
                .size(11.0)
                .color(TEXT_DIM),
        );
        ui.text_edit_singleline(&mut self.video_options.ffmpeg);
        ui.label(RichText::new("Output MP4 path").size(11.0).color(TEXT_DIM));
        ui.add(
            egui::TextEdit::singleline(&mut self.video_options.output).desired_width(f32::INFINITY),
        );
        if ui.button("Generate a new output name").clicked() {
            let parent = std::path::Path::new(&self.video_options.output)
                .parent()
                .map(std::path::Path::to_path_buf);
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            self.video_options.output = parent
                .unwrap_or_else(|| std::path::PathBuf::from("."))
                .join(format!("genbrot-{stamp}.mp4"))
                .to_string_lossy()
                .into_owned();
        }
        ui.label(
            RichText::new(format!(
                "{} frames · existing files are protected",
                self.video_options.output_frames()
            ))
            .size(11.0)
            .color(TEXT_DIM),
        );
    }

    fn export_actions(&mut self, ui: &mut egui::Ui) {
        self.processor_controls(ui);
        self.precision_hint(ui, true);
        ui.checkbox(&mut self.video_options.checkpoints, "Save frame checkpoints")
            .on_hover_text("Keep rendered PNG frames beside the MP4 so you can pause and resume. Long clips can use substantial disk space.");
        self.inspection_buttons(ui);
        self.queue_controls(ui);
        if self.active_video.is_none() && self.checked.is_none() && !self.queue.tools_busy() {
            if ui.button("Resume original export…").on_hover_text("Choose resume.mandelbrot in the saved .mp4.frames folder. The current edit stays open.").clicked(){
                self.resume_original(ui.ctx());
            }
            self.export_summary(ui, false);
            if ui
                .add_enabled(
                    self.formula.can_render(),
                    egui::Button::new(if self.video_options.checkpoints {
                        "Export / resume MP4"
                    } else {
                        "Export video with FFmpeg"
                    }),
                )
                .on_disabled_hover_text("Fix the formula before exporting.")
                .clicked()
            {
                self.start_video(ui.ctx(), VideoJob::Export);
            }
            if self.video_options.draft_needs_bars() {
                ui.checkbox(&mut self.pad_drafts,"Fit draft with black bars")
                    .on_hover_text("Keeps the full view within 854 × 480. Turn off for a larger draft without bars.");
            }
            self.export_summary(ui, true);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(self.formula.can_render(), egui::Button::new("Draft MP4"))
                    .on_hover_text(
                        "Drafts target 854 × 480, up to 15 FPS and one sample per pixel. Wide or tall drafts use black bars by default.",
                    )
                    .clicked()
                {
                    self.start_video(ui.ctx(), VideoJob::Draft);
                }
                if ui
                    .add_enabled(
                        self.formula.can_render(),
                        egui::Button::new("Estimate time"),
                    )
                    .on_hover_text("Time sample frames using the selected render settings.")
                    .clicked()
                {
                    self.start_video(ui.ctx(), VideoJob::Estimate);
                }
            });
        } else {
            if let Some(active) = &self.active_video {
                if active.job != VideoJob::Estimate {
                    ui.add(egui::ProgressBar::new(self.video_progress).show_percentage());
                }
                let label = if active.resumable {
                    "Pause export"
                } else {
                    "Cancel"
                };
                if ui.button(label).clicked() {
                    self.queue.running = false;
                    active.control.cancel();
                    self.video_status = "Stopping…".into();
                }
            }
        }
    }
}
