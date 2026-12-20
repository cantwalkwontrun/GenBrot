#[cfg(test)]
use super::ACCENT;
use super::{TEXT_DIM, formula_editor::parameter_slider};
use crate::formula::Parameter;
use crate::timeline::{Interpolation, KeyRef, Position, Repeats, Timing, Tracks};
use eframe::egui::{self, Color32, RichText, Sense, Stroke, pos2, vec2};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct TimelineEditor {
    pub open: bool,
    pub play_blocked: bool,
    pub preview: bool,
    pub position: Position,
    pub tracks: Tracks,
    selected: Option<String>,
    selected_keys: BTreeSet<KeyRef>,
    key_drag: Option<KeyDrag>,
    pub history_buttons: (bool, bool),
    pub restore: Option<bool>,
    playback: Option<(Instant, u32)>,
    repeats: Repeats,
    output_index: Option<u32>,
    scrubbing: bool,
    message: Option<&'static str>,
}

impl TimelineEditor {
    pub fn is_moving(&self) -> bool {
        self.preview && (self.playback.is_some() || self.scrubbing)
    }

    pub fn play_from_start(&mut self, options: &crate::video::VideoOptions) {
        self.pause();
        self.clear_selection();
        self.set_repeats(options);
        self.open = true;
        self.display_output(options.timing(), 0);
        self.playback = Some((Instant::now(), 0));
    }

    pub fn pause(&mut self) {
        self.playback = None;
        self.scrubbing = false;
    }

    pub fn set_repeats(&mut self, options: &crate::video::VideoOptions) {
        if self.repeats != options.repeats() {
            self.pause();
            self.output_index = None;
            self.repeats = options.repeats();
        }
    }

    pub fn restore_repeat_frame(&mut self, timing: Timing, frame: Option<u32>) {
        self.output_index = frame.filter(|&index| {
            index < self.repeats.frames(timing)
                && self.repeats.source(timing, index) == timing.frame(self.position)
        });
    }

    pub fn output_frame(&self, timing: Timing) -> u32 {
        let source = timing.frame(self.position);
        self.output_index
            .filter(|&index| {
                index < self.repeats.frames(timing) && self.repeats.source(timing, index) == source
            })
            .unwrap_or(source)
    }

    fn display_output(&mut self, timing: Timing, index: u32) {
        self.position = timing.position(self.repeats.source(timing, index));
        self.output_index = Some(index);
        self.preview = true;
    }

    pub fn clear_selection(&mut self) {
        self.selected_keys.clear();
        self.key_drag = None;
        self.message = None;
    }

    pub fn close(&mut self) {
        self.clear_selection();
        self.key_drag = None;
        self.open = false;
        self.preview = false;
        self.pause();
    }

    // Keep the exact selected key for editing, even when retiming puts two keys
    // on the same output frame. Only sample the preview on the export grid.
    pub fn preview_position(&self, timing: Timing) -> Position {
        timing.position(timing.frame(self.position))
    }

    pub fn seek_cinema(&mut self, p: Position, timing: Timing) {
        self.clear_selection();
        self.seek_key(p, timing);
    }
    fn seek_key(&mut self, p: Position, timing: Timing) {
        let output = self.output_frame(timing);
        self.playback = None;
        let cycle = self.repeats.cycle(timing);
        let base = output / cycle * cycle;
        let source = timing.frame(p);
        let backwards = self.repeats.ping_pong && output % cycle > timing.last_frame();
        let offset = if backwards && (source != 0 || base + cycle < self.repeats.frames(timing)) {
            cycle - source
        } else {
            source
        };
        self.position = p;
        self.restore_repeat_frame(timing, Some(base + offset));
        self.open = true;
        self.preview = true;
    }

    fn cinema_lane<const N: usize>(
        &mut self,
        ui: &mut egui::Ui,
        timing: Timing,
        label: &str,
        keys: &crate::cinema::Keys<N>,
        active: bool,
        summary: String,
    ) {
        let selected = timing.frame(self.position);
        let collision = keys
            .windows(2)
            .any(|s| timing.frame(s[0].0) == timing.frame(s[1].0));
        let accent = if collision {
            ui.visuals().warn_fg_color
        } else if active {
            ui.visuals().hyperlink_color
        } else {
            ui.visuals().weak_text_color()
        };
        ui.horizontal(|ui| {
            let title = if collision {
                format!("{label} !")
            } else {
                label.into()
            };
            ui.add_sized(
                [82., 20.],
                egui::Label::new(RichText::new(title).color(accent)),
            )
            .on_hover_text(if collision {
                "Multiple keys share a frame. Move them apart in the sidebar."
            } else {
                "Select a diamond to edit its key in the sidebar."
            });
            let width = (ui.available_width() * 0.63).max(40.);
            let (rect, response) = ui.allocate_exact_size(vec2(width, 19.), Sense::click());
            let track = rect.shrink2(vec2(6., 0.));
            let x = |frame: u32| {
                track.left() + track.width() * frame as f32 / timing.last_frame().max(1) as f32
            };
            let y = track.center().y;
            ui.painter().hline(
                track.x_range(),
                y,
                Stroke::new(1., accent.gamma_multiply(0.42)),
            );
            for (p, _) in keys {
                let c = pos2(x(timing.frame(*p)), y);
                let size = if timing.frame(*p) == selected { 6. } else { 4. };
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![
                        c + vec2(0., -size),
                        c + vec2(size, 0.),
                        c + vec2(0., size),
                        c - vec2(size, 0.),
                    ],
                    accent,
                    Stroke::NONE,
                ));
            }
            ui.painter().vline(
                x(selected),
                rect.y_range(),
                Stroke::new(1., ui.visuals().text_color()),
            );
            if response.clicked()
                && let Some(pos) = response.interact_pointer_pos()
            {
                let nearest = keys.iter().min_by(|a, b| {
                    (x(timing.frame(a.0)) - pos.x)
                        .abs()
                        .total_cmp(&(x(timing.frame(b.0)) - pos.x).abs())
                });
                let at = nearest
                    .filter(|k| (x(timing.frame(k.0)) - pos.x).abs() < 8.)
                    .map(|k| k.0)
                    .unwrap_or_else(|| {
                        timing.position(
                            (((pos.x - track.left()) / track.width()).clamp(0., 1.)
                                * timing.last_frame() as f32)
                                .round() as u32,
                        )
                    });
                self.seek_cinema(at, timing);
            }
            ui.add(egui::Label::new(&summary).truncate())
                .on_hover_text(summary);
        });
    }
    pub fn retime(&mut self, _timing: Timing) {
        self.pause();
        self.output_index = None;
        self.clear_selection();
        // Keep the exact timestamp. preview_position alone snaps to the new grid.
    }

    fn seek(&mut self, position: Position) {
        self.playback = None;
        if self.position != position {
            self.output_index = None;
        }
        self.position = position;
        self.preview = true;
    }

    /// Follow wall time so a slow render can skip ahead instead of queuing frames.
    pub fn advance(&mut self, ctx: &egui::Context, timing: Timing) -> bool {
        let Some((start, first_frame)) = self.playback else {
            return false;
        };
        self.clear_selection();
        let elapsed_frames = (start.elapsed().as_secs_f64() * f64::from(timing.fps)) as u32;
        let last = self.repeats.frames(timing) - 1;
        let frame = first_frame.saturating_add(elapsed_frames).min(last);
        let old = self.position;
        self.display_output(timing, frame);
        if frame < last {
            ctx.request_repaint_after(Duration::from_secs_f64(1.0 / f64::from(timing.fps.max(30))));
        } else {
            self.pause();
        }
        old != self.position
    }

    /// Reports changes that affect the image at the playhead.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        timing: Timing,
        parameters: &[Parameter],
        colours: &crate::fractal::ColourSettings,
    ) -> bool {
        let before = (self.preview, self.position, self.is_moving());
        let tracks_before = self.tracks.clone();
        let output_frames = self.repeats.frames(timing);
        self.scrubbing = false;
        let mut edited = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Timeline");
            let playing = self.playback.is_some();
            if ui
                .add_enabled(
                    playing || (!self.play_blocked && output_frames > 1),
                    egui::Button::new(if playing { "Pause" } else { "Play" }),
                )
                .on_disabled_hover_text(if self.play_blocked {
                    "Correct the formula to start playback."
                } else {
                    "Add another frame to play."
                })
                .clicked()
            {
                if playing {
                    self.pause();
                } else {
                    let frame = self.output_frame(timing);
                    let first = if frame == output_frames - 1 { 0 } else { frame };
                    self.display_output(timing, first);
                    self.playback = Some((Instant::now(), first));
                    ui.ctx().request_repaint();
                }
            }
            if ui
                .button(if self.preview {
                    "Back to live"
                } else {
                    "Preview"
                })
                .clicked()
            {
                if self.preview {
                    self.preview = false;
                    self.pause();
                } else {
                    self.seek(self.position);
                }
            }
            if ui.button("Close").clicked() {
                self.close();
            }
            if ui
                .add_enabled(self.history_buttons.0, egui::Button::new("Undo"))
                .clicked()
            {
                self.restore = Some(true);
            }
            if ui
                .add_enabled(self.history_buttons.1, egui::Button::new("Redo"))
                .clicked()
            {
                self.restore = Some(false);
            }
            let command = ui
                .add_enabled(
                    !parameters.is_empty(),
                    egui::Button::new("Key all live values"),
                )
                .on_hover_text(
                    "Add a key here for every Formula editor slider using its live value.",
                );
            if command.is_pointer_button_down_on() {
                self.pause();
            }
            if command.clicked() {
                let mut tracks = self.tracks.clone();
                match parameters.iter().try_for_each(|parameter| {
                    tracks.set_key(&parameter.name, self.position, parameter.value)
                }) {
                    Ok(()) => {
                        self.tracks = tracks;
                        self.seek(self.position);
                        self.message = None;
                        edited = true;
                    }
                    Err(error) => self.message = Some(error),
                }
            }
            let output = self.output_frame(timing);
            ui.label(
                RichText::new(format!(
                    "{:.2} s  ·  Frame {} / {}  ·  Source {}",
                    f64::from(output) / f64::from(timing.fps),
                    output + 1,
                    output_frames,
                    timing.frame(self.position) + 1
                ))
                .color(TEXT_DIM),
            )
            .on_hover_text(format!(
                "Source frame {} of {}. Edit these keys once for every play.",
                timing.frame(self.position) + 1,
                timing.frames()
            ));
        });
        if !self.open {
            return before.0;
        }
        ui.horizontal(|ui| {
            ui.label("Scrub");
            ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(32.0);
            let mut frame = self.output_frame(timing) + 1;
            let scrub = ui.add_enabled(
                output_frames > 1,
                egui::Slider::new(&mut frame, 1..=output_frames)
                    .smart_aim(false)
                    .trailing_fill(true),
            );
            if scrub.changed() {
                self.clear_selection();
                self.pause();
                self.display_output(timing, frame - 1);
            }
            self.scrubbing = scrub.dragged();
        });

        let p = self.preview_position(timing);
        let cam = &colours.camera;
        let [r, t, z] = cam.timed_pose(p, timing, self.repeats.ping_pong);
        self.cinema_lane(
            ui,
            timing,
            "Camera",
            &cam.keys,
            cam.recorded || cam.animate,
            format!("{r:.1}° · tilt {t:.1}° · lens {z:.2}×"),
        );
        let mut fx = colours.effects.clone();
        fx.at(p, timing.frame(p));
        let levels = fx.base();
        let mut text = if fx.enabled {
            format!("Mix {:.0}%", fx.mix * 100.)
        } else {
            "Bypassed".to_owned()
        };
        for (level, name) in levels.iter().zip(crate::cinema::CHANNELS) {
            if *level > 0. {
                text.push_str(&format!(" · {name} {:.1}%", level * 100.));
            }
        }
        self.cinema_lane(
            ui,
            timing,
            "Effects",
            &fx.keys,
            fx.enabled && fx.recorded,
            text,
        );
        if parameters.is_empty() {
            ui.small("Use Camera and Effects in the sidebars to add keys. Named formula parameters appear here too.");
        } else {
            if !parameters
                .iter()
                .any(|parameter| Some(&parameter.name) == self.selected.as_ref())
            {
                self.selected = Some(parameters[0].name.clone());
            }
            egui::ScrollArea::vertical()
                .id_salt("parameter_tracks")
                .max_height((ui.available_height() - 92.0).max(30.0))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (index, parameter) in parameters.iter().enumerate() {
                        ui.push_id(&parameter.name, |ui| {
                            self.track_row(ui, parameter, timing, index)
                        });
                    }
                });

            if let Some(parameter) = parameters
                .iter()
                .find(|parameter| Some(&parameter.name) == self.selected.as_ref())
            {
                edited |= self.edit_track(ui, parameter, timing);
            }
        }
        if let Some(error) = self.message {
            ui.colored_label(Color32::LIGHT_RED, error);
        }
        edited |= self.tracks != tracks_before;
        edited || before != (self.preview, self.position, self.is_moving())
    }

    fn track_row(
        &mut self,
        ui: &mut egui::Ui,
        parameter: &Parameter,
        timing: Timing,
        index: usize,
    ) {
        ui.horizontal(|ui| {
            let selected = self.selected.as_deref() == Some(parameter.name.as_str());
            let track = self.tracks.track(&parameter.name);
            let source = timing.frame(self.position);
            let value = track.and_then(|t| t.sample(timing.position(source))).unwrap_or(parameter.value);
            let collision = track.is_some_and(|t| t.has_collision(timing));
            let mut text = RichText::new(format!("{} {value:.4}", parameter.name)).monospace();
            if collision {
                text = text.color(ui.visuals().warn_fg_color);
            }
            let label = egui::Button::new(text)
                .selected(selected)
                .wrap_mode(egui::TextWrapMode::Truncate);
            if ui
                .add_sized([100.0, 22.0], label)
                .on_hover_text(format!("{} = {value} at source frame {}{}",parameter.name,source+1,if collision {"\nMultiple keys share a frame. Move the highlighted keys apart or increase FPS."}else{""}))
                .clicked()
            {
                self.clear_selection();
                self.selected = Some(parameter.name.clone());
            }
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click_and_drag());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    true,
                    format!(
                        "{} keyframes, frame {}. Left and right arrows select keys.",
                        parameter.name,
                        timing.frame(self.position) + 1
                    ),
                )
            });
            if response.has_focus() {
                ui.memory_mut(|mem| {
                    mem.set_focus_lock_filter(
                        response.id,
                        egui::EventFilter {
                            horizontal_arrows: true,
                            ..Default::default()
                        },
                    )
                });
                let direction = ui.input(|i| {
                    [
                        egui::Key::ArrowLeft,
                        egui::Key::ArrowRight,
                        egui::Key::Home,
                        egui::Key::End,
                    ]
                    .into_iter()
                    .find(|k| i.key_pressed(*k))
                });
                if let Some(direction) = direction
                    && let Some(track) = self.tracks.track(&parameter.name)
                {
                    let keys = track.keys();
                    let key = match direction {
                        egui::Key::ArrowLeft => keys
                            .iter()
                            .rev()
                            .find(|k| k.position < self.position)
                            .or(keys.first()),
                        egui::Key::ArrowRight => keys
                            .iter()
                            .find(|k| k.position > self.position)
                            .or(keys.last()),
                        egui::Key::Home => keys.first(),
                        _ => keys.last(),
                    };
                    if let Some(key) = key.copied() {
                        self.clear_selection();
                        self.selected = Some(parameter.name.clone());
                        self.selected_keys.insert(KeyRef {
                            name: parameter.name.clone(),
                            position: key.position,
                        });
                        self.seek_key(key.position,timing);
                    }
                }
            }
            let rail = rect.shrink2(vec2(8.0, 0.0));
            let x_at = |position: Position| rail.left() + rail.width() * position.fraction() as f32;
            ui.painter()
                .rect_filled(rect, 3.0, ui.visuals().widgets.inactive.bg_fill);
            if response.has_focus() {
                ui.painter().rect_stroke(
                    rect,
                    4.0,
                    Stroke::new(1.5, Color32::WHITE),
                    egui::StrokeKind::Inside,
                );
            }
            for tick in 0..=4 {
                let x = rail.left() + rail.width() * tick as f32 / 4.0;
                ui.painter().vline(
                    x,
                    rail.y_range(),
                    Stroke::new(1.0, Color32::from_white_alpha(25)),
                );
            }

            let colour = if index % 2 == 1 {
                Color32::from_rgb(189, 160, 239)
            } else {
                ui.visuals().hyperlink_color
            };
            ui.painter().hline(
                rail.x_range(),
                rail.center().y,
                Stroke::new(1., colour.gamma_multiply(0.4)),
            );
            let track = self.tracks.track(&parameter.name);
            let nearest_key = |pointer: egui::Pos2| {
                track?
                    .keys()
                    .iter()
                    .copied()
                    .filter(|key| (x_at(key.position) - pointer.x).abs() < 8.0)
                    .min_by(|a, b| {
                        (x_at(a.position) - pointer.x)
                            .abs()
                            .total_cmp(&(x_at(b.position) - pointer.x).abs())
                    })
            };
            let nearest = response.hover_pos().and_then(nearest_key);
            let press=super::navigation::pressed_at(&response);
            if press.is_some(){self.playback=None;}
            let complete=press.zip(super::navigation::release_position(ui.ctx())).filter(|(a,b)|a.distance(*b)>4.);
            let drag_start = complete.map(|(a,_)|a).or_else(||response
                .drag_started()
                .then(|| ui.input(|input| input.pointer.press_origin()))
                .flatten())
                .and_then(|pointer| nearest_key(pointer).map(|key| (pointer, key)));
            if let Some(track) = track {
                for (i,key) in track.keys().iter().enumerate() {
                    let collides=collision && [i.checked_sub(1),Some(i+1)].into_iter().flatten()
                        .filter_map(|j|track.keys().get(j)).any(|other|timing.frame(other.position)==timing.frame(key.position));
                    let center = pos2(x_at(key.position), rail.center().y);
                    let points = vec![
                        center + vec2(0.0, -5.0),
                        center + vec2(5.0, 0.0),
                        center + vec2(0.0, 5.0),
                        center + vec2(-5.0, 0.0),
                    ];
                    let chosen = self.selected_keys.contains(&KeyRef {
                        name: parameter.name.clone(),
                        position: key.position,
                    });
                    if chosen {
                        ui.painter()
                            .circle_stroke(center, 8.0, Stroke::new(1.5, Color32::WHITE));
                    }
                    let colour = if collides {ui.visuals().warn_fg_color} else if selected && key.position == self.position {
                        Color32::WHITE
                    } else {
                        colour
                    };
                    ui.painter()
                        .add(egui::Shape::convex_polygon(points, colour, Stroke::NONE));
                }
            }

            let position_at = |pointer: egui::Pos2| {
                Position::from_fraction(f64::from(
                    (pointer.x - rail.left()) / rail.width().max(1.0),
                ))
            };
            let add_to_selection =
                ui.input(|input| input.modifiers.command || input.modifiers.shift);
            if let Some((pointer, key)) = drag_start {
                let anchor = KeyRef {
                    name: parameter.name.clone(),
                    position: key.position,
                };
                if !self.selected_keys.contains(&anchor) {
                    if !add_to_selection {
                        self.selected_keys.clear();
                    }
                    self.selected_keys.insert(anchor.clone());
                }
                self.key_drag = Some(KeyDrag {
                    anchor,
                    grabbed_at: position_at(pointer),
                    originals: self.selected_keys.clone(),
                    before: self.tracks.clone(),
                });
            }
            if (complete.is_some() || response.clicked() || response.dragged() || response.drag_stopped())
                && let Some(pointer) = super::navigation::release_position(ui.ctx()).or_else(||response.interact_pointer_pos())
            {
                response.request_focus();
                let raw_position = position_at(pointer);
                let snapped = timing.position(timing.frame(raw_position));
                let position = if let Some(drag) = self.key_drag.as_ref() {
                    let requested = drag
                        .anchor
                        .position
                        .shifted(raw_position.offset_from(drag.grabbed_at));
                    let frame = |position| i64::from(timing.frame(position));
                    let min = drag
                        .originals
                        .iter()
                        .map(|key| frame(key.position))
                        .min()
                        .unwrap();
                    let max = drag
                        .originals
                        .iter()
                        .map(|key| frame(key.position))
                        .max()
                        .unwrap();
                    let offset = (frame(requested) - frame(drag.anchor.position))
                        .clamp(-min, i64::from(timing.last_frame()) - max);
                    match drag.before.shifted_keys(&drag.originals, timing, offset) {
                        Ok(tracks) => {
                            self.tracks = tracks;
                            self.selected_keys = drag
                                .originals
                                .iter()
                                .map(|key| KeyRef {
                                    name: key.name.clone(),
                                    position: timing.shifted_position(key.position, offset),
                                })
                                .collect();
                            self.message = None;
                            timing.shifted_position(drag.anchor.position, offset)
                        }
                        Err(error) => {
                            self.message = Some(error);
                            self.position
                        }
                    }
                } else if response.clicked()
                    && let Some(key) = nearest
                {
                    let key = KeyRef {
                        name: parameter.name.clone(),
                        position: key.position,
                    };
                    let position = key.position;
                    if !add_to_selection {
                        self.selected_keys.clear();
                        self.selected_keys.insert(key);
                    } else if !self.selected_keys.remove(&key) {
                        self.selected_keys.insert(key);
                    }
                    self.message = None;
                    position
                } else {
                    if !add_to_selection {
                        self.selected_keys.clear();
                    }
                    self.message = None;
                    snapped
                };
                self.selected = Some(parameter.name.clone());
                self.seek_key(position,timing);
                self.scrubbing |= response.dragged();
            }
            if complete.is_some() || response.drag_stopped() {
                self.key_drag = None;
            }
            ui.painter().vline(
                x_at(self.position),
                rail.y_range(),
                Stroke::new(1.5, Color32::LIGHT_BLUE),
            );
            if let Some(key) = nearest {
                response.on_hover_text(format!(
                    "{:.3} s  ·  {} = {}\nDrag to move · Ctrl-click to select several keys",
                    timing.seconds_at(key.position),
                    parameter.name,
                    key.value
                ));
            }
        });
    }

    fn edit_track(&mut self, ui: &mut egui::Ui, parameter: &Parameter, timing: Timing) -> bool {
        let name = &parameter.name;
        let track = self.tracks.track(name);
        let key = track.and_then(|track| track.key_at(self.position));
        let preview = self.preview_position(timing);
        let preview_value = track.and_then(|t| t.sample(preview));
        let mut interpolation = track.map_or(Interpolation::Linear, |track| track.interpolation);
        let mut value = track
            .and_then(|track| track.sample(self.position))
            .unwrap_or(parameter.value);
        let mut edited = false;

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(name).monospace())
                .on_hover_text("Move the value slider to add or update a key at this time.");
            if preview != self.position
                && let Some(sample) = preview_value
            {
                ui.small(format!("Frame value {sample:.5}"))
                    .on_hover_text("This key lies between frames. The slider edits the exact key. Preview and export use the nearest frame.");
            }
            let min = parameter.min.min(value);
            let max = parameter.max.max(value);
            let slider = ui
                .add(parameter_slider(&mut value, min, max).clamping(egui::SliderClamping::Edits));
            if slider.is_pointer_button_down_on(){self.pause();}
            if slider.changed() {
                edited |= self.set_key(name, value);
            }
            self.scrubbing |= slider.dragged();
            let command=ui
                .button("Add key")
                .on_hover_text("Keep the current value at the playhead.");
            if command.is_pointer_button_down_on() { self.pause(); }
            if command.clicked()
            {
                edited |= self.set_key(name, value);
            }
            let command=ui
                .button("Key live value")
                .on_hover_text(
                    "Copy this parameter from the Formula editor into a key at the playhead.",
                );
            if command.is_pointer_button_down_on() { self.pause(); }
            if command.clicked()
            {
                edited |= self.set_key(name, parameter.value);
            }
        });
        if self.tracks.track(name).is_some() {
            ui.horizontal_wrapped(|ui| {
                let before = interpolation;
                egui::ComboBox::from_id_salt("track_interpolation")
                    .selected_text(interpolation.name())
                    .show_ui(ui, |ui| {
                        for mode in Interpolation::ALL {
                            ui.selectable_value(&mut interpolation, mode, mode.name())
                                .on_hover_text(mode.describe());
                        }
                    });
                if interpolation != before {
                    self.tracks.set_interpolation(name, interpolation);
                    self.seek(self.position);
                    edited = true;
                }
                if let Some(key) = key {
                    let mut easing = key.easing;
                    egui::ComboBox::from_id_salt("key_segment_easing")
                        .selected_text(easing.map_or("Segment: track default".to_owned(), |mode| {
                            format!("Segment: {}", mode.name())
                        }))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut easing, None, "Track default");
                            for mode in Interpolation::ALL {
                                ui.selectable_value(&mut easing, Some(mode), mode.name())
                                    .on_hover_text(mode.describe());
                            }
                        })
                        .response
                        .on_hover_text("How this key moves towards the next key on this track.");
                    if easing != key.easing {
                        self.tracks.set_segment_easing(name, key.position, easing);
                        self.seek(self.position);
                        edited = true;
                    }
                    let mut frame = timing.frame(key.position) + 1;
                    let frame_control = ui
                        .add_enabled(
                            timing.frames() > 1,
                            egui::DragValue::new(&mut frame)
                                .range(1..=timing.frames())
                                .prefix("Key frame "),
                        )
                        .on_hover_text("Drag or type to move this key to another frame.");
                    self.scrubbing |= frame_control.dragged();
                    if frame_control.is_pointer_button_down_on() {
                        self.playback = None;
                    }
                    if super::navigation::frame_drag(
                        &frame_control,
                        timing.frame(key.position) + 1,
                        &mut frame,
                        timing.frames(),
                    ) {
                        let target = timing.position(frame - 1);
                        match self.tracks.move_key(name, key.position, target, timing) {
                            Ok(()) => {
                                self.seek_key(target, timing);
                                self.selected_keys.clear();
                                self.selected_keys.insert(KeyRef {
                                    name: name.clone(),
                                    position: target,
                                });
                                self.message = None;
                                edited = true;
                            }
                            Err(error) => self.message = Some(error),
                        }
                    }
                }
                let command = ui.add_enabled(
                    key.is_some() || !self.selected_keys.is_empty(),
                    egui::Button::new(if self.selected_keys.is_empty() {
                        format!("Delete {name} key")
                    } else {
                        format!("Delete selected ({})", self.selected_keys.len())
                    }),
                );
                if command.is_pointer_button_down_on() {
                    self.pause();
                }
                if command.clicked() {
                    if self.selected_keys.is_empty() {
                        self.tracks.remove_key(name, self.position);
                    } else {
                        for key in std::mem::take(&mut self.selected_keys) {
                            self.tracks.remove_key(&key.name, key.position);
                        }
                    }
                    self.seek(self.position);
                    self.message = None;
                    edited = true;
                }
            });
        }
        edited
    }

    fn set_key(&mut self, name: &str, value: f64) -> bool {
        match self.tracks.set_key(name, self.position, value) {
            Ok(()) => {
                self.selected_keys.clear();
                self.selected_keys.insert(KeyRef {
                    name: name.to_owned(),
                    position: self.position,
                });
                self.seek(self.position);
                self.message = None;
                true
            }
            Err(error) => {
                self.message = Some(error);
                false
            }
        }
    }
}
struct KeyDrag {
    anchor: KeyRef,
    grabbed_at: Position,
    originals: BTreeSet<KeyRef>,
    before: Tracks,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pausing_on_the_return_pass_keeps_the_output_frame_and_source_key() {
        let mut editor = TimelineEditor::default();
        let options = crate::video::VideoOptions {
            fps: 4,
            seconds: 1.0,
            repeat_count: 2,
            ping_pong: true,
            ..Default::default()
        };
        let timing = options.timing();
        editor.set_repeats(&options);
        editor.display_output(timing, 10);
        editor.pause();
        assert_eq!(editor.output_frame(timing), 10);
        assert_eq!(editor.preview_position(timing), timing.position(2));
        editor.playback = Some((Instant::now() - Duration::from_secs(3), 10));
        assert!(editor.advance(&egui::Context::default(), timing));
        assert_eq!(editor.output_frame(timing), 11);
        assert_eq!(editor.preview_position(timing), timing.position(1));
        assert!(!editor.is_moving());
        assert!(editor.set_key("a", 0.1));
        assert_eq!(editor.output_frame(timing), 11);
        editor.seek_key(timing.position(2), timing);
        assert_eq!(editor.output_frame(timing), 10);
        editor.seek_key(timing.position(1), timing);
        assert_eq!(editor.output_frame(timing), 11);
    }

    #[test]
    fn keyboard_moves_between_diamonds_and_row_change_disarms_delete() {
        let context = egui::Context::default();
        super::super::configure_style(&context);
        let timing = Timing {
            fps: 30,
            seconds: 1.0,
        };
        let parameters = crate::formula::JULIA.settings().parameters;
        let mut editor = TimelineEditor {
            open: true,
            ..Default::default()
        };
        for name in ["a", "b"] {
            editor.tracks.set_key(name, Position::START, 0.0).unwrap();
            editor.tracks.set_key(name, Position::END, 1.0).unwrap();
        }
        let draw = |editor: &mut TimelineEditor, events| {
            crate::app::headless(
                &context,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(pos2(0., 0.), vec2(950., 350.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show(ui, timing, &parameters, &Default::default());
                },
            )
        };
        let output = draw(&mut editor, vec![]);
        let label = |name: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text)
                        if text.galley.job.text.split_whitespace().next() == Some(name) =>
                    {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap()
        };
        let click = |editor: &mut TimelineEditor, pos| {
            for pressed in [true, false] {
                draw(
                    editor,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        click(&mut editor, pos2(400., label("a").y));
        draw(
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(editor.position, Position::END);
        assert_eq!(editor.selected_keys.len(), 1);
        click(&mut editor, label("b"));
        assert!(editor.selected_keys.is_empty());
        assert_eq!(editor.selected.as_deref(), Some("b"));
    }

    #[test]
    fn ctrl_selected_diamonds_drag_together_as_one_undoable_edit() {
        let context = egui::Context::default();
        super::super::configure_style(&context);
        let timing = Timing {
            fps: 11,
            seconds: 1.0,
        };
        let mut editor = TimelineEditor {
            open: true,
            ..Default::default()
        };
        editor
            .tracks
            .set_key("a", timing.position(2), -0.2)
            .unwrap();
        editor.tracks.set_key("b", timing.position(4), 0.6).unwrap();
        editor
            .tracks
            .set_segment_easing("a", timing.position(2), Some(Interpolation::Hold));
        let mut history = super::super::editing::History::default();
        let mut project = super::super::Studio::with_context(&context).project_snapshot();
        let before = editor.tracks.clone();
        let parameters = crate::formula::JULIA.settings().parameters;
        let mut frame = |mut events: Vec<_>, modifiers| {
            events.insert(0, egui::Event::ModifiersChanged(modifiers));
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    pos2(0.0, 0.0),
                    vec2(850.0, 320.0),
                )),
                events,
                ..Default::default()
            };
            project.tracks = editor.tracks.clone();
            let previous = project.clone();
            let result = crate::app::headless(&context, input, |ui| {
                editor.show(ui, timing, &parameters, &Default::default());
            });
            project.tracks = editor.tracks.clone();
            history.observe(previous, &project, context.input(|i| i.pointer.any_down()));
            result
        };
        let normal = egui::Modifiers::NONE;
        let ctrl = egui::Modifiers {
            ctrl: true,
            command: true,
            ..normal
        };
        let drawn = frame(Vec::new(), normal);
        let diamonds: Vec<_> = drawn
            .shapes
            .iter()
            .filter_map(|clipped| {
                if let egui::Shape::Path(path) = &clipped.shape
                    && path.closed
                    && (path.fill == ACCENT || path.fill == Color32::from_rgb(189, 160, 239))
                    && path.points.len() == 4
                {
                    Some(path.points[0] + vec2(0.0, 5.0))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(diamonds.len(), 2);
        let (a, b) = (diamonds[0], diamonds[1]);
        let button = |pos, pressed, modifiers| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        };
        for (point, modifiers) in [(a, normal), (b, ctrl)] {
            frame(
                vec![
                    egui::Event::PointerMoved(point),
                    button(point, true, modifiers),
                ],
                modifiers,
            );
            frame(vec![button(point, false, modifiers)], modifiers);
        }
        frame(
            vec![egui::Event::PointerMoved(a), button(a, true, normal)],
            normal,
        );
        let distance = vec2(b.x - a.x, 0.0);
        frame(vec![egui::Event::PointerMoved(a + distance * 0.5)], normal);
        let finish = a + distance;
        frame(vec![egui::Event::PointerMoved(finish)], normal);
        frame(vec![button(finish, false, normal)], normal);
        let moved = editor.tracks.clone();
        let first = moved.track("a").unwrap().keys()[0];
        let second = moved.track("b").unwrap().keys()[0];
        assert_eq!(
            (first.position, second.position),
            (timing.position(4), timing.position(6))
        );
        assert_eq!(first.easing, Some(Interpolation::Hold));
        let previous = history.step(true, project).unwrap();
        assert_eq!(previous.tracks, before);
        assert!(!history.can_undo());
        assert_eq!(history.step(false, previous).unwrap().tracks, moved);
    }
}

#[cfg(test)]
mod preview5_keys {
    use super::*;
    use crate::app::{Studio, headless};
    use crate::cinema::Camera;

    fn click_camera(ctx: &egui::Context, studio: &mut Studio, label: &str) {
        let mut draw = |events| {
            headless(
                ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(pos2(0., 0.), vec2(400., 1600.))),
                    events,
                    ..Default::default()
                },
                |ui| studio.camera_controls(ui),
            )
        };
        let f = draw(vec![]);
        let p = f
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text == label => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()).center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing control {label}"));
        let button = |pressed| egui::Event::PointerButton {
            pos: p,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Default::default(),
        };
        draw(vec![
            egui::Event::PointerMoved(p),
            button(true),
            button(false),
        ]);
    }

    #[test]
    fn retiming_does_not_redirect_remove_key_to_a_neighbour() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.);
        s.video_options.fps = 30;
        s.video_options.seconds = 1.;
        let old = s.video_timing();
        let a = (old.position(1), [15., 0., 1.]);
        let b = (old.position(2), [35., 0., 1.]);
        s.colours.camera = Camera {
            recorded: true,
            keys: vec![a, b],
            ..Default::default()
        };
        s.timeline.seek_cinema(b.0, old);
        s.video_options.fps = 4;
        s.timeline.retime(s.video_timing());
        assert_eq!(
            s.timeline.preview_position(s.video_timing()),
            Position::START
        );
        click_camera(&ctx, &mut s, "Camera · advanced");
        click_camera(&ctx, &mut s, "Remove key");
        assert_eq!(
            s.colours.camera.keys,
            vec![a],
            "selected second key before changing FPS"
        );
    }

    #[test]
    fn advanced_automation_should_not_alias_every_turn_to_zero() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.);
        s.video_options.fps = 4;
        s.video_options.seconds = 1.;
        s.video_options.ping_pong = false;
        s.colours.camera = Camera {
            axes: [0., 0., 1., 0., 0., 0., 1., 4.],
            ..Default::default()
        };
        click_camera(&ctx, &mut s, "Camera · advanced");
        click_camera(&ctx, &mut s, "Automate camera");
        let c = &s.colours.camera;
        assert!(c.animate);
        let t = s.video_timing();
        let angles: Vec<_> = (0..t.frames())
            .map(|i| c.timed_pose(t.position(i), t, false)[0])
            .collect();
        assert!(
            t.frames() >= c.minimum_frames(false),
            "four requested turns sampled as {angles:?}, need at least 16 frames"
        );
    }

    #[test]
    fn shortest_just_below_half_a_turn_takes_the_positive_arc() {
        let end = f32::from_bits(180f32.to_bits() - 1);
        let c = Camera {
            shortest: true,
            recorded: true,
            keys: vec![
                (Position::START, [0., 0., 1.]),
                (Position::END, [end, 0., 1.]),
            ],
            ..Default::default()
        };
        assert!(c.valid());
        let r = c.key_pose(Position::from_fraction(0.5))[0];
        assert!(
            (r - end / 2.).abs() < 0.001,
            "0 -> {end} passed through {r}"
        );
    }

    #[test]
    fn reverse_seek_preserves_each_interior_key_and_repeat() {
        for n in 3..=32 {
            let t = Timing {
                fps: n,
                seconds: 1.,
            };
            let repeats = Repeats {
                ping_pong: true,
                count: 3,
            };
            let mut e = TimelineEditor {
                repeats,
                ..Default::default()
            };
            for base in [0, repeats.cycle(t), 2 * repeats.cycle(t)] {
                e.display_output(t, base + n);
                for i in 1..t.last_frame() {
                    e.seek_cinema(t.position(i), t);
                    assert_eq!(e.output_frame(t), base + repeats.cycle(t) - i);
                    assert_eq!(e.preview_position(t), t.position(i));
                }
            }
        }
    }
}

#[cfg(test)]
mod test_keys;

#[cfg(test)]
include!("timeline_editor/audit_keys.rs");
