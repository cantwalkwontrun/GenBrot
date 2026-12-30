use super::*;

impl Studio {
    pub(super) fn schedule(&mut self, width: usize, height: usize) {
        if width == 0 || height == 0 {
            return;
        }
        let Ok(formula) = self.formula.active() else {
            return;
        };
        self.render_size = (width, height);
        self.fast_preview = self.preview_moving();
        let reduced = self.fast_preview && self.appearance.fast_motion;
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let mut fade = None;
        let (view, formula, max_iterations, samples) = if self.timeline.preview {
            let video = self.video_request(formula);
            let position = self.timeline.preview_position(video.timing());
            self.requested_timeline_time = Some(video.timing().seconds_at(position));
            self.requested_grid = Some(video.timing());
            if !video.camera_within_formula_limit() {
                self.timeline.pause();
                self.status =
                    "A camera capture is too deep for this formula. Clear it in Video Export."
                        .into();
                self.rendering = false;
                self.needs_render = false;
                return;
            }
            let sample = video.options.sample(video.timing().frame(position));
            let weight = sample.blend;
            let position = sample.position;
            if sample.transition() {
                let (view, formula) = video.geometry_at(crate::timeline::Position::START);
                fade = Some((view, formula, weight));
            }
            let (view, formula) = video.geometry_at(position);
            let iterations = video.options.iterations;
            let detail = if !reduced {
                (iterations, video.options.samples)
            } else if formula.is_none() && view.zoom >= 9.0 {
                (iterations.min(150_000), 1)
            } else {
                (iterations.min(128), 1)
            };
            (view, formula, detail.0, detail.1)
        } else {
            self.requested_timeline_time = None;
            self.requested_grid = None;
            let (iterations, samples) = if reduced {
                let limit = if formula.is_some() {
                    128
                } else if self.view.zoom >= 9.0 {
                    150_000
                } else {
                    600
                };
                (self.iterations.min(limit), 1)
            } else {
                (self.iterations, self.samples)
            };
            (
                self.view.clone().with_camera(&self.colours.camera),
                formula,
                iterations,
                samples,
            )
        };
        let full_samples = samples;
        let samples = if self.preview_width.is_some() {
            still::fitting_samples(width, height, samples, fade.is_some())
        } else {
            samples
        };
        let job = RenderRequest {
            camera_aspect: if self.timeline.preview {
                Some(self.video_options.width as f64 / self.video_options.height as f64)
            } else {
                self.canvas_size.map(|[w, h]| w as f64 / h as f64)
            },
            generation,
            view,
            formula,
            width,
            height,
            max_iterations,
            samples,
        };
        let check = job.check_precision().and_then(|()| {
            if let Some((view, formula, _)) = &fade {
                RenderRequest {
                    view: view.clone(),
                    formula: formula.clone(),
                    ..job.clone()
                }
                .check_precision()?;
            }
            Ok(())
        });
        if let Err(message) = check {
            self.timeline.pause();
            self.status = message;
            self.rendering = false;
            self.needs_render = false;
            return;
        }
        self.navigation.requested = Some(job.view.clone());
        let tiles = if !self.appearance.fast_motion
            && !self.timeline.preview
            && job.width * job.height >= 1_000_000
            && !self.animate
        {
            let mut colours = self.colours.clone();
            colours.phase = (colours.phase + self.colour_motion).rem_euclid(1.);
            Some(self.tiles.plan(
                &job,
                self.displayed.as_deref(),
                colours,
                self.library.vision,
            ))
        } else {
            None
        };
        let job = RenderJob {
            tiles,
            coarse_pass: self.appearance.fast_motion && !(self.appearance.adaptive && reduced),
            backend: self.backend,
            request: job,
            fade,
        };
        let mut still = job.clone();
        still.tiles = None;
        still.request.samples = full_samples;
        self.still.source = Some(still);
        self.performance.start_frame(generation, reduced);
        if self.sender.send(job).is_ok() {
            self.rendering = true;
            self.status = "Rendering preview…".into();
        } else {
            self.rendering = false;
            self.status = "Render worker stopped".into();
        }
        self.needs_render = false;
    }

    pub(super) fn receive(&mut self) {
        while let Ok((image, fade)) = self.receiver.try_recv() {
            if image.generation != self.generation.load(Ordering::Relaxed) {
                continue;
            }
            self.rendering = image.preview;
            self.status = if image.preview {
                format!("{} · refining detail…", image.renderer)
            } else {
                format!(
                    "{} × {} · {:.2} s · {}",
                    image.width,
                    image.height,
                    image.elapsed.as_secs_f32(),
                    image.renderer
                )
            };
            self.fade = fade;
            self.rendered = Some(Arc::new(image));
            self.navigation
                .rendered
                .clone_from(&self.navigation.requested);
            self.rendered_timeline_time = self.requested_timeline_time;
            self.rendered_grid = self.requested_grid;
            self.needs_colour = true;
        }
    }

    pub(super) fn image_colours(&self) -> ColourSettings {
        self.rendered_timeline_time.map_or_else(
            || {
                let mut colours = self.colours.clone();
                colours.phase = (colours.phase + self.colour_motion).rem_euclid(1.0);
                colours
            },
            |seconds| {
                let timing = self.rendered_grid.unwrap_or_else(|| self.video_timing());
                let frame = (seconds * timing.fps as f64).round() as u32;
                let (frame, seconds) = if self.video_options.blend_weight(frame) == 1. {
                    (0, 0.)
                } else {
                    (frame, seconds)
                };
                let mut c =
                    video::colour_at(&self.colours, self.video_options.colour_speed, seconds);
                c.effects.at(timing.position(frame), frame);
                c
            },
        )
    }

    pub(super) fn update_texture(&mut self, context: &egui::Context) {
        let result = self.colour_worker.poll().unwrap_or_else(|_| {
            // Don't automatically repeat a job that may have caused the failure.
            self.status = "Colour worker stopped. Adjust the preview to retry.".into();
            None
        });
        if let Some((frame, colour_image, compute, vision)) = result
            && vision == self.library.vision
            && (self.timeline.is_moving() || self.animate || frame.colours == self.image_colours())
            && self.rendered.as_ref().is_some_and(|latest| {
                let current =
                    latest.generation == frame.generation && latest.preview == frame.preview;
                let same_mode = frame.time.is_some() == self.timeline.preview;
                let latest_request = frame.generation == self.generation.load(Ordering::Relaxed);
                same_mode
                    && ((self.appearance.fast_motion && self.preview_moving())
                        || (current
                            && (!self.needs_render || self.preview_moving())
                            && latest_request
                            && (self.appearance.fast_motion || !frame.preview)))
            })
        {
            self.loupe = Default::default();
            self.performance
                .finish_frame(&frame, &self.appearance, compute);
            self.performance.shown_grid = self.rendered_grid;
            self.displayed = Some(Arc::new(frame));
            self.navigation
                .displayed
                .clone_from(&self.navigation.colouring);
            match &mut self.texture {
                Some(texture) => texture.set(colour_image, TextureOptions::LINEAR),
                None => {
                    self.texture = Some(context.load_texture(
                        "mandelbrot",
                        colour_image,
                        TextureOptions::LINEAR,
                    ))
                }
            }
        }
        if self.needs_colour
            && !self.colour_worker.busy
            && let Some(image) = &self.rendered
        {
            self.navigation
                .colouring
                .clone_from(&self.navigation.rendered);
            let colours = self.image_colours();
            let cached = self
                .tiles
                .take_rgba(image.generation, &colours, self.library.vision);
            let submission = self.colour_worker.submit(
                Arc::clone(image),
                colours,
                self.library.vision,
                self.rendered_timeline_time,
                self.fade.clone().map(|(image, weight)| {
                    (image, weight, {
                        let mut c = self.colours.clone();
                        c.effects.at(crate::timeline::Position::START, 0);
                        c
                    })
                }),
                cached,
            );
            match submission {
                Ok(()) => self.needs_colour = false,
                Err(error) => self.status = format!("Could not colour preview: {error}"),
            }
        }
    }
    pub(super) fn preview_moving(&self) -> bool {
        self.timeline.is_moving()
            || self.navigation.moving()
            || self.zoom_drag_range.is_some()
            || self.pan_drag.is_some()
    }
    pub(super) fn motion_quality(&mut self, ui: &mut egui::Ui) {
        let previous = (self.appearance.fast_motion, self.appearance.adaptive);
        ui.horizontal(|ui|{
            ui.label("Motion");
            ui.selectable_value(&mut self.appearance.fast_motion,false,"Sharp").on_hover_text("Render zoom and playback at the selected preview resolution and detail. Demanding views can update more slowly.");
            ui.selectable_value(&mut self.appearance.fast_motion,true,"Fast").on_hover_text("Temporarily reduce resolution while navigating and playing.");
        });
        if self.appearance.fast_motion {
            ui.checkbox(&mut self.appearance.adaptive, "Adaptive playback");
            if self.appearance.adaptive {
                ui.label("Target frames per second");
                ui.add(egui::Slider::new(&mut self.appearance.target_fps, 5..=60));
                ui.label("Minimum moving edge");
                ui.add(
                    egui::Slider::new(&mut self.appearance.floor, 128..=3840)
                        .step_by(32.)
                        .suffix(" px"),
                );
                ui.small("Up to 4K in motion, limited by the preview size. Full detail returns on pause.");
            }
        }
        if (self.appearance.fast_motion, self.appearance.adaptive) != previous {
            self.needs_render = true;
            self.rendering = false;
        }
    }
    pub(super) fn canvas(&mut self, ui: &mut egui::Ui) {
        let available = ui.available_size();
        let sense = if self.timeline.preview || self.path_overlay.open {
            Sense::hover()
        } else {
            Sense::click_and_drag()
        };
        let (id, canvas) = ui.allocate_space(available);
        ui.painter()
            .rect_filled(canvas, 0.0, Color32::from_rgb(8, 9, 18));
        let target = if self.timeline.preview {
            egui::vec2(
                self.video_options.width as f32,
                self.video_options.height as f32,
            )
        } else if self.preview_width.is_some() {
            egui::vec2(16., 9.)
        } else {
            canvas.size()
        };
        if target.x <= 0. || target.y <= 0. || !canvas.is_positive() {
            return;
        }
        let scale = (canvas.width() / target.x).min(canvas.height() / target.y);
        let rect = egui::Rect::from_center_size(canvas.center(), target * scale);
        let response = ui.interact(rect, id, sense);
        let editing_path = self.path_overlay.open && !self.timeline.preview;
        if editing_path {
            self.stop_navigation();
        } else {
            self.navigate_canvas(&response, rect);
        }
        self.paint_canvas(ui, rect);
        let generation = self.generation.load(Ordering::Relaxed);
        let complete = self
            .displayed
            .as_ref()
            .is_some_and(|f| f.generation == generation && !f.preview);
        let mut tile_colours = self.colours.clone();
        tile_colours.phase = (tile_colours.phase + self.colour_motion).rem_euclid(1.);
        self.tiles.paint(
            ui,
            rect,
            generation,
            complete || !self.tiles_match_view(),
            &tile_colours,
            self.library.vision,
        );
        if editing_path {
            self.paint_path(ui, rect);
        }
        if !editing_path
            && self.show_loupe
            && complete
            && let Some(frame) = &self.displayed
            && let Some(p) = response.hover_pos()
        {
            let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
            self.loupe.show(
                ui,
                frame,
                egui::emath::RectTransform::from_to(rect, uv) * p,
                rect,
                uv,
            );
        }
        if self.library.vision != library::Vision::Normal {
            let tag = egui::Rect::from_min_size(
                rect.left_top() + egui::vec2(6., 6.),
                egui::vec2(176., 24.),
            );
            ui.painter()
                .rect_filled(tag, 4., Color32::from_black_alpha(205));
            ui.painter().text(
                tag.center(),
                egui::Align2::CENTER_CENTER,
                format!("Preview · {}", self.library.vision.label()),
                egui::FontId::proportional(13.),
                Color32::WHITE,
            );
        }
        let pixels_per_point = ui.ctx().pixels_per_point();
        let requested = if let Some(w) = self.preview_width {
            let size = egui::vec2(w as f32, (w * 9 / 16) as f32);
            target * (size.x / target.x).min(size.y / target.y)
        } else {
            rect.size() * pixels_per_point * self.quality
        };
        let (width, height) = (requested.x.max(1.), requested.y.max(1.));
        let moving = self.preview_moving();
        let reduced = moving && self.appearance.fast_motion;
        let edge = if !reduced {
            7680
        } else if self.appearance.adaptive {
            self.performance.adaptive_edge.max(self.appearance.floor)
        } else if self.navigation.moving() {
            if self.formula.enabled {
                384
            } else if self.view.zoom >= 9. {
                144
            } else {
                960
            }
        } else {
            640
        };
        let samples = if reduced {
            1
        } else if self.timeline.preview && !self.video_follow_live {
            self.video_options.samples
        } else {
            self.samples
        };
        let side = ui.ctx().input(|i| i.max_texture_side).min(edge);
        let blend = self.timeline.preview
            && self
                .video_options
                .blend_weight(self.video_timing().frame(self.timeline.position))
                > 0.;
        let (size, samples) = if self.preview_width.is_some() {
            let size = still::preview_size(width, height, side, 1, blend);
            (size, still::fitting_samples(size.0, size.1, samples, blend))
        } else {
            (
                still::preview_size(width, height, side, samples, blend),
                samples,
            )
        };
        self.preview_info = still::diagnostics(
            [width, height],
            size,
            side,
            samples,
            blend,
            reduced,
            if self.timeline.preview {
                self.video_options.width as f32 / self.video_options.height as f32
            } else {
                rect.width() / rect.height().max(1.)
            },
        );
        if !moving {
            self.detail_size = size;
        }
        let canvas_size = if let Some(w) = self.preview_width {
            [w, w * 9 / 16]
        } else {
            [rect.width(), rect.height()].map(|v| (v * pixels_per_point).round().max(1.) as usize)
        };
        let resized = !self.timeline.preview && self.canvas_size != Some(canvas_size);
        let mode_changed = moving != self.fast_preview
            || self.timeline.preview != self.requested_timeline_time.is_some();
        // In sharp mode let both workers finish a frame before taking the
        // latest pointer or playhead position. Otherwise fast input can cancel
        // every full-resolution image before it reaches the display.
        let pending_colour = !self.appearance.fast_motion
            && self.colour_worker.busy
            && self.rendered.as_ref().is_some_and(|r| {
                self.displayed
                    .as_ref()
                    .is_none_or(|f| f.generation != r.generation)
            });
        if (self.needs_render || size != self.render_size || mode_changed || resized)
            && (!moving || (!self.rendering && !pending_colour) || mode_changed)
            && self.formula.can_render()
        {
            self.canvas_size = Some(canvas_size);
            self.schedule(size.0, size.1);
        }
    }
}
