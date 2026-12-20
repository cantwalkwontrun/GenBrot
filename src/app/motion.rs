//! Build simple moves with the same camera, captures and timing as Video Export.
//! The draft only becomes project state when the user applies it.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Move {
    Spin,
    ZoomIn,
    ZoomOut,
    SpinZoom,
    Orbit,
    Pulse,
}

impl Move {
    fn spins(self) -> bool {
        matches!(self, Self::Spin | Self::SpinZoom)
    }
    fn zooms(self) -> bool {
        matches!(self, Self::ZoomIn | Self::ZoomOut | Self::SpinZoom)
    }
}

pub(super) struct Panel {
    kind: Move,
    clockwise: bool,
    turns: u32,
    factor: f64,
    cycles: u32,
    push: f32,
    sweep: f32,
    ease: bool,
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            kind: Move::Spin,
            clockwise: true,
            turns: 1,
            factor: 8.,
            cycles: 1,
            push: 0.5,
            sweep: 45.,
            ease: true,
        }
    }
}

impl Panel {
    fn magnification(zoom: f64) -> String {
        let factor = 10f64.powf(zoom);
        if factor >= 10000. {
            format!("10^{zoom:.2}×")
        } else {
            format!("{}×", (factor * 100.).round() / 100.)
        }
    }
    fn endpoints(&self, live: f64, limit: f64) -> [f64; 2] {
        if !self.kind.zooms() {
            return [live; 2];
        }
        let distance = self.factor.log10().min(limit);
        if self.kind == Move::ZoomOut {
            let start = live.max(distance);
            [start, start - distance]
        } else {
            let end = (live + distance).min(limit);
            [end - distance, end]
        }
    }

    fn automation(&self) -> [f32; 5] {
        let mut axes = [0., 0., 0., 1., 0.];
        if self.kind.spins() {
            axes[4] = self.turns as f32 * if self.clockwise { 1. } else { -1. };
        } else if self.kind == Move::Orbit {
            axes[0] = self.sweep;
            axes[1] = 18.;
            axes[3] = self.cycles as f32;
        } else if self.kind == Move::Pulse {
            axes[2] = self.push;
            axes[3] = self.cycles as f32;
        }
        axes
    }
}

impl Studio {
    pub(super) fn path_link_controls(&mut self, ui: &mut egui::Ui) {
        ui.add_enabled_ui(!self.timeline.preview, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Live");
                for (i, (name, slot)) in [("A", &mut self.video_start), ("B", &mut self.video_end)].into_iter().enumerate() {
                    let state = if slot.is_some() {
                        if self.follow_path && self.linked_points[i] { "linked" } else { "pinned" }
                    } else if i == 1 { "from A" } else { "live" };
                    let can_pin=slot.is_some() || !self.coordinate_dirty;
                    if ui.add_enabled(can_pin, egui::Button::selectable(slot.is_some(),format!("{name} · {state}")))
                        .on_disabled_hover_text("Apply the precise coordinates before capturing.")
                        .on_hover_text("Pin or release this capture. An unpinned end follows the start plus Zoom change.")
                        .clicked() {
                        *slot = if slot.is_some() { None } else { Some(self.view.clone()) };
                        self.needs_render = true;
                    }
                }
            });
            self.reconcile_links();
            let captured=[self.video_start.is_some(),self.video_end.is_some()];
            if ui.add_enabled(captured != [false,false],egui::Checkbox::new(&mut self.follow_path,"Move camera path with preview"))
                .on_hover_text("Move selected captures with the live view. This choice lasts for this editing session.")
                .changed() && self.follow_path {
                self.linked_points=captured;
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("Move");
                for (label,points) in [("Neither",[false,false]),("A",[true,false]),("B",[false,true]),("Both",[true,true])] {
                    let enabled=(!points[0] || captured[0]) && (!points[1] || captured[1]);
                    let selected=if self.follow_path {self.linked_points} else {[false;2]};
                    if ui.add_enabled(enabled,egui::Button::selectable(selected==points,label))
                        .on_disabled_hover_text("Pin this capture first.").clicked() {
                        self.linked_points=points;
                        self.follow_path=points!=[false;2];
                    }
                }
            });
        });
    }

    pub(super) fn reconcile_links(&mut self) {
        if self.follow_path {
            self.linked_points[0] &= self.video_start.is_some();
            self.linked_points[1] &= self.video_end.is_some();
            self.follow_path = self.linked_points != [false; 2];
        }
    }

    pub(super) fn shift_captures(&mut self, dx: &Fixed, dy: &Fixed, linked: [bool; 2]) -> bool {
        let mut points = [self.video_start.clone(), self.video_end.clone()];
        for (point, link) in points.iter_mut().zip(linked) {
            if link
                && let Some(v) = point
                && !v.shift(dx, dy)
            {
                self.project_files.status =
                    "Camera path would exceed the coordinate limit. No points moved.".into();
                return false;
            }
        }
        [self.video_start, self.video_end] = points;
        true
    }

    fn reframe_move(&mut self) {
        let q = self.video_request(None);
        let dx = self.view.re.sub(&q.start.re);
        let dy = self.view.im.sub(&q.start.im);
        self.needs_render |= self.shift_captures(&dx, &dy, [true, true]);
    }

    pub(super) fn active_minimum(&self) -> u32 {
        let minimum = self
            .colours
            .camera
            .minimum_frames(self.video_options.ping_pong);
        let request = self.video_request(None);
        let travel = request.start.zoom != request.end.zoom
            || request.start.re != request.end.re
            || request.start.im != request.end.im
            || (self.colours.camera.recorded && self.colours.camera.keys.len() > 1);
        let lower = if travel {
            minimum.max(
                2 + u32::from(self.video_options.ping_pong || self.video_options.blend_frames > 0),
            )
        } else {
            minimum
        };
        request.useful_grid(lower, self.video_timing().frames().max(lower + 256))
    }

    pub(super) fn fit_automation(&mut self) {
        let minimum = self.active_minimum();
        let frames = self.video_timing().frames();
        let minimum = self
            .video_request(None)
            .useful_grid(minimum.max(frames), frames.max(minimum) + 256);
        if frames < minimum {
            self.video_options.set_forward_frames(minimum);
            self.timeline.retime(self.video_timing());
            self.project_files.status =
                format!("Duration extended to {minimum} frames for visible camera motion.");
        }
    }

    fn apply_move(&mut self) {
        if !self.formula.can_render() || (self.coordinate_dirty && !self.apply_coordinate_inputs())
        {
            return;
        }
        self.stop_navigation();
        let [from, to] = self.motion.endpoints(self.view.zoom, self.zoom_limit());
        // Follow the live view when possible. Anchor the start explicitly if
        // zooming out from overview or zooming in close to the precision limit.
        self.follow_path = false;
        self.video_start = ((from - self.view.zoom).abs() > 1e-12).then(|| View {
            zoom: from,
            ..self.view.clone()
        });
        self.video_end = None;
        self.video_options.zoom_change = to - from;
        if self.motion.kind.zooms() {
            self.video_options.smooth_camera = self.motion.ease;
        }
        let camera = &mut self.colours.camera;
        camera.recorded = false;
        camera.axes[3..].copy_from_slice(&self.motion.automation());
        camera.animate = !matches!(self.motion.kind, Move::ZoomIn | Move::ZoomOut);
        // Keep fast spins and cyclic moves visible even on a one-frame project.
        let minimum = self.minimum_frames();
        if self.video_timing().frames() < minimum {
            self.video_options.set_forward_frames(minimum);
        }
        self.timeline.play_from_start(&self.video_options);
        self.needs_render = true;
    }

    fn minimum_frames(&self) -> u32 {
        (match self.motion.kind {
            Move::Orbit | Move::Pulse => self.motion.cycles * 4,
            Move::Spin | Move::SpinZoom => self.motion.turns * 4,
            _ => {
                2 + u32::from(self.video_options.blend_frames > 0 && !self.video_options.ping_pong)
            }
        }) + u32::from(self.video_options.ping_pong)
    }

    pub(super) fn motion_controls(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Animate camera").show(ui, |ui| {
            self.path_controls(ui);
            if self.path_overlay.open && !self.timeline.preview{
                ui.checkbox(&mut self.video_options.focal_path,"Follow zoom towards target");
                ui.horizontal_wrapped(|ui|{
                    if ui.add_enabled(self.formula.can_render(),egui::Button::new("Play path")).on_disabled_hover_text("Correct the formula to preview the path.").clicked(){
                        self.timeline.play_from_start(&self.video_options);
                        self.needs_render=true;
                        ui.ctx().request_repaint();
                    }
                    if ui.button("Clear captures").clicked(){self.video_start=None;self.video_end=None;}
                });
                ui.separator();
            }
            ui.small("Choose a move around the live centre.");
            if self.timeline.preview { ui.small("Back to live lets you reframe the shot."); }
            if self.video_start.is_none() && self.video_end.is_some() {
                ui.small("Start follows the live view. End is captured.");
            }
            if self.video_start.is_some(){
                ui.small(if self.follow_path {"Linked captures follow live pans."}else{"Camera start pinned to captured coordinates."});
                if ui.add_enabled(!self.timeline.preview,egui::Button::new("Reframe move here")).on_hover_text("Move both captures by the same offset so the path starts at the live centre. Keep the zoom and direction.").clicked(){
                    self.reframe_move();
                }
            }
            let panel = &mut self.motion;
            for pair in [
                [(Move::Spin, "Spin"), (Move::SpinZoom, "Spin + zoom")],
                [(Move::ZoomIn, "Zoom in"), (Move::ZoomOut, "Zoom out")],
                [(Move::Orbit, "Orbit"), (Move::Pulse, "Push + return")],
            ] {
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - ui.spacing().item_spacing.x) / 2.;
                    for (kind, title) in pair {
                        if ui.add_sized([w, 25.], egui::Button::new(title).selected(panel.kind == kind)).clicked() {
                            panel.kind = kind;
                        }
                    }
                });
            }
            ui.spacing_mut().slider_width = (ui.available_width() - 78.).max(55.);
            if panel.kind.spins() {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut panel.clockwise, true, "Clockwise");
                    ui.selectable_value(&mut panel.clockwise, false, "Anticlockwise");
                });
                ui.label("Full turns");
                ui.add(egui::Slider::new(&mut panel.turns, 1..=4));
            }
            if panel.kind.zooms() {
                ui.label("Zoom factor");
                ui.add(egui::Slider::new(&mut panel.factor, 1.1..=1000.).logarithmic(true).suffix("×"));
                ui.checkbox(&mut panel.ease, "Ease in and out");
            }
            if matches!(panel.kind, Move::Orbit | Move::Pulse) {
                ui.label("Cycles");
                ui.add(egui::Slider::new(&mut panel.cycles, 1..=8));
                if panel.kind == Move::Pulse {
                    ui.label("Extra magnification");
                    ui.add(egui::Slider::new(&mut panel.push, 0.05..=0.75).suffix("×"));
                } else {
                    ui.label("Swing angle");
                    ui.add(egui::Slider::new(&mut panel.sweep, 5.0..=180.).suffix("°"));
                }
            }
            ui.label("Forward duration · shared with video");
            let mut seconds = self.video_options.seconds;
            if ui.add(egui::Slider::new(&mut seconds, 0.25..=MAX_SECONDS as f64).logarithmic(true).suffix(" s").clamping(egui::SliderClamping::Edits)).changed() {
                let frames = (seconds * self.video_options.fps as f64).round() as u32;
                self.video_options.set_forward_frames(frames.max(self.active_minimum())); self.fit_automation();
                self.timeline.retime(self.video_timing());
                self.needs_render |= self.timeline.preview;
            }
            let timing = self.video_timing();
            self.camera_summary(ui);
            let min=self.minimum_frames();
            ui.small(format!("Minimum {min} frames · {:.3} s at {} fps",min as f64 / timing.fps as f64,timing.fps));
            if self.video_options.active_blend()>0 && self.motion.kind.zooms(){
                ui.colored_label(ui.visuals().warn_fg_color,"Loop blend replaces the final zoom frame with the start. Use ping-pong to reach both ends.");
            }
            if timing.frames() < self.minimum_frames() {
                ui.small(format!("Applying extends the move to {} frames.",self.minimum_frames()));
            }
            if self.motion.kind.zooms() {
                let [a,b] = self.motion.endpoints(self.view.zoom, self.zoom_limit());
                ui.small(format!("View  {} to {}", Panel::magnification(a), Panel::magnification(b)));
            }
            if self.video_start.is_some() || self.video_end.is_some() || self.colours.camera.recorded {
                ui.colored_label(ui.visuals().warn_fg_color, "Apply replaces captures and pauses camera keys. Undo restores the previous move.");
            }
            if self.video_options.active_blend() > 0 { ui.small("Video loop blend fades back to the start."); }
            if self.video_options.ping_pong { ui.small("Ping-pong plays the move in reverse too."); }
            if ui.add_enabled(self.formula.can_render(), egui::Button::new("Apply and play").min_size(egui::vec2(ui.available_width(),30.))).clicked() {
                self.apply_move();
                ui.ctx().request_repaint();
            }
            if self.timeline.preview {
                ui.horizontal_wrapped(|ui| {
                    if self.timeline.is_moving() && ui.button("Pause").clicked() {
                        self.timeline.pause();
                    }
                    if ui.button("Back to live").clicked() {
                        self.timeline.close();
                        self.needs_render = true;
                    }
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Position;
    #[test]
    fn narrow_sidebar_applies_a_move_and_returns_to_live() {
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.);
        let mut s = Studio::with_context(&ctx);
        let draw = |s: &mut Studio, events| {
            headless(
                &ctx,
                egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(250., 800.),
                    )),
                    ..Default::default()
                },
                |ui| s.motion_controls(ui),
            )
        };
        for label in [
            "Animate camera",
            "Spin + zoom",
            "Apply and play",
            "Pause",
            "Back to live",
        ] {
            let output = draw(&mut s, vec![]);
            let rect = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) if t.galley.job.text == label => {
                        Some(t.galley.rect.translate(t.pos.to_vec2()))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {label}"));
            assert!(rect.right() <= 250., "{label} clipped");
            let pos = rect.center();
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            draw(
                &mut s,
                vec![egui::Event::PointerMoved(pos), button(true), button(false)],
            );
            if label == "Apply and play" {
                assert!(
                    s.timeline.is_moving()
                        && s.video_options.zoom_change > 0.
                        && s.colours.camera.animate
                );
            }
            if label == "Pause" {
                assert!(!s.timeline.is_moving() && s.timeline.preview);
            }
        }
        assert!(!s.timeline.preview);
    }

    #[test]
    fn camera_moves_reuse_export_geometry_preserve_tracks_and_round_trip() {
        let mut s = Studio::with_context(&egui::Context::default());
        s.colours
            .camera
            .keys
            .push((Position::START, [19., 20., 2.]));
        s.colours.camera.recorded = true;
        s.colours.effects.keys.push((Position::END, [0.1; 16]));
        s.video_options.set_forward_frames(120);
        s.video_end = Some(View {
            zoom: 100.,
            ..Default::default()
        });
        let before = s.project_snapshot();
        s.motion.kind = Move::SpinZoom;
        s.motion.clockwise = false;
        s.motion.factor = 100.;
        s.apply_move();
        assert!(s.timeline.open && s.timeline.preview && s.timeline.is_moving());
        assert!(!s.colours.camera.recorded);
        assert_eq!(s.colours.camera.keys.len(), 1);
        assert_eq!(s.colours.effects.keys.len(), 1);
        let q = s.video_request(None);
        let p = q.timing().position(30);
        let pose = q.colours.camera.timed_pose(p, q.timing(), false);
        assert!((pose[0] + 90.).abs() < 1e-4);
        assert_eq!((q.start.zoom, q.end.zoom), (0., 2.));
        s.timeline.seek_cinema(p, q.timing());
        s.schedule(20, 12);
        let preview = &s.still.source.as_ref().unwrap().request.view;
        let export = q.frame_request(p).view;
        assert_eq!(preview.zoom, export.zoom);
        assert_eq!(preview.lens, export.lens);
        let saved = s.project_snapshot();
        s.apply_project(saved.clone()).unwrap();
        assert_eq!(
            s.video_request(None).frame_request(p).view.lens,
            export.lens
        );
        s.history.skip = false;
        s.history.observe(before, &saved, false);
        s.restore_edit(true);
        assert!(s.colours.camera.recorded);
        assert_eq!(s.video_end.as_ref().unwrap().zoom, 100.);
    }
    #[test]
    fn moves_fit_the_limits_and_one_frame_projects() {
        let mut s = Studio::with_context(&egui::Context::default());
        for kind in [
            Move::Spin,
            Move::ZoomIn,
            Move::ZoomOut,
            Move::SpinZoom,
            Move::Orbit,
            Move::Pulse,
        ] {
            for zoom in [0., MAX_ZOOM] {
                s.view.zoom = zoom;
                s.motion.kind = kind;
                s.video_options.ping_pong = true;
                s.video_options.set_forward_frames(1);
                s.apply_move();
                let q = s.video_request(None);
                assert!(q.colours.camera.valid());
                assert!(q.timing().frames() >= 3);
                assert!(q.start.zoom >= 0. && q.end.zoom <= MAX_ZOOM);
                if kind.zooms() {
                    assert!(((q.end.zoom - q.start.zoom).abs() - 8f64.log10()).abs() < 1e-10);
                    assert_eq!(q.end.zoom < q.start.zoom, kind == Move::ZoomOut);
                } else {
                    assert!(q.colours.camera.animate);
                }
            }
        }
    }
}

#[cfg(test)]
mod motion_regressions {
    use super::*;
    use egui::{pos2, vec2};
    fn label(frame: &egui::FullOutput, label: &str) -> egui::Pos2 {
        frame
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text == label => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()).center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {label}"))
    }
    fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Default::default(),
        }
    }
    fn move_to(p: egui::Pos2) -> egui::Event {
        egui::Event::PointerMoved(p)
    }
    #[test]
    fn reverse() {
        let s = Studio::with_context(&egui::Context::default());
        let mut q = s.video_request(None);
        q.options.fps = 3;
        q.options.seconds = 1.;
        q.options.ping_pong = true;
        q.options.repeat_count = 1;
        q.start.zoom = 10.;
        q.start.re = Fixed::parse("-0.743").unwrap();
        q.end.zoom = 0.;
        q.end.re = Fixed::parse("-0.5").unwrap();
        let reported = q.peak_step();
        let height = q.options.height as f64;
        let mut actual = Vec::new();
        let frame = |idx| {
            q.geometry_at(
                q.timing()
                    .position(q.options.repeats().source(q.timing(), idx)),
            )
            .0
        };
        for i in 0..q.options.output_frames() - 1 {
            let a = frame(i);
            let b = frame(i + 1);
            let [dx, dy] = b
                .lens
                .inverse(a.re.sub(&b.re).to_f64(), a.im.sub(&b.im).to_f64());
            actual.push(dx.hypot(dy) * height / b.span());
        }
        assert_eq!(reported.0, actual.iter().copied().fold(0., f64::max));
    }
    #[test]
    fn replace() {
        let mut s = Studio::with_context(&egui::Context::default());
        s.view.zoom = 80.;
        s.video_start = Some(s.view.clone());
        s.video_end = Some(s.view.clone());
        s.replace_formula(JULIA.settings(), None);
        let q = s.video_request(s.formula.active().unwrap());
        assert!(s.video_start.is_none() && s.video_end.is_none());
        assert!(video::validate_render(&q).is_ok());
    }
    #[test]
    fn preset() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut s = Studio::with_context(&ctx);
        s.preset_store = Some(dir.path().join("presets.json"));
        s.preset_name = "Quick spin + zoom".into();
        s.motion.kind = Move::SpinZoom;
        s.motion.factor = 100.;
        s.apply_move();
        let q = s.video_request(None);
        s.save_user_preset();
        let i = s.selected_preset.unwrap();
        s.apply_user_preset(i);
        let after = s.video_request(None);
        assert_eq!(q.end.zoom, after.end.zoom);
    }
    #[test]
    fn reframe() {
        let mut s = Studio::with_context(&egui::Context::default());
        s.motion.kind = Move::ZoomOut;
        s.motion.factor = 8.;
        s.apply_move();
        s.timeline.close();
        s.pan_by(0.1, 0.);
        s.reframe_move();
        let q = s.video_request(None);
        assert_eq!(q.start.re, s.view.re);
        assert_eq!(q.end.re, s.view.re);
    }
    #[test]
    fn overlap() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        s.path_overlay.open = true;
        s.quality = 0.25;
        let mut end = s.view.clone();
        end.translate(217. / 320. * end.span(), 142. / 320. * end.span());
        s.video_end = Some(end.clone());
        let draw = |s: &mut Studio, events| {
            headless(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(500., 320.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| s.canvas(ui),
            )
        };
        let out = draw(&mut s, vec![]);
        let b = label(&out, "B");
        let d = label(&out, "Done");
        draw(&mut s, vec![move_to(b), button(b, true)]);
        draw(&mut s, vec![move_to(b - vec2(50., -30.))]);
        draw(&mut s, vec![button(b - vec2(50., -30.), false)]);
        assert!(b.distance(d) > 30.);
    }
    #[test]
    fn snap() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        let draw = |s: &mut Studio, events| {
            let mut centre = egui::Pos2::ZERO;
            headless(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(500., 320.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.spacing_mut().slider_width = 280.;
                    let x = ui.cursor().left();
                    s.pan_control(ui, true);
                    centre = pos2(x + 140., ui.min_rect().bottom() - 8.);
                },
            );
            centre
        };
        let p = draw(&mut s, vec![]);
        draw(&mut s, vec![move_to(p), button(p, true)]);
        draw(&mut s, vec![move_to(p - vec2(90., 0.))]);
        draw(&mut s, vec![move_to(p + vec2(25., 0.))]);
        let snapped = s.view.re.to_f64();
        draw(&mut s, vec![]);
        let stationary = s.view.re.to_f64();
        draw(&mut s, vec![button(p + vec2(25., 0.), false)]);
        assert_eq!(snapped, -0.5);
        assert_eq!(snapped, stationary);
        assert_eq!(snapped, s.view.re.to_f64());
    }
}
#[test]
fn retiming_checks_active_spin_under_draft() {
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|style| style.animation_time = 0.);
    let mut s = Studio::with_context(&ctx);
    s.video_options.fps = 8;
    s.video_options.seconds = 5.;
    s.video_options.colour_speed = 0.;
    s.motion.kind = Move::Spin;
    s.motion.turns = 4;
    s.apply_move();
    s.timeline.close();
    s.motion.kind = Move::ZoomIn;
    let draw = |s: &mut Studio, events| {
        headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(260., 720.),
                )),
                events,
                ..Default::default()
            },
            |ui| s.motion_controls(ui),
        )
    };
    let find = |frame: &egui::FullOutput, label: &str| {
        frame
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text.starts_with(label) => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {label}"))
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: Default::default(),
    };
    let f = draw(&mut s, vec![]);
    let at = find(&f, "Animate camera").center();
    draw(
        &mut s,
        vec![
            egui::Event::PointerMoved(at),
            button(at, true),
            button(at, false),
        ],
    );
    let f = draw(&mut s, vec![]);
    let r = find(&f, "Forward duration");
    let at = egui::pos2(r.left() + 8., r.bottom() + 12.);
    draw(
        &mut s,
        vec![egui::Event::PointerMoved(at), button(at, true)],
    );
    draw(&mut s, vec![button(at, false)]);
    let q = s.video_request(None);
    let timing = q.timing();
    assert!(timing.frames() >= 16);
}

#[cfg(test)]
mod preview5_motion {
    use super::*;

    fn label(frame: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        frame.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.job.text == label => {
                Some(t.galley.rect.translate(t.pos.to_vec2()).center())
            }
            _ => None,
        })
    }

    #[test]
    fn reversed_nearby_handles_should_be_separately_draggable() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        let mut end = s.view.clone();
        end.translate(-32. * end.span() / 320., 0.);
        s.video_end = Some(end);
        s.path_overlay.open = true;
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500., 320.));
        let frame = headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ui| s.paint_path(ui, rect),
        );
        let a = label(&frame, "A").unwrap();
        let b = label(&frame, "B").unwrap();
        assert!(
            a.distance(b) >= 30.,
            "A={a:?} B={b:?}, separation {} pt",
            a.distance(b)
        );
    }

    #[test]
    fn reframe_should_preserve_a_saveable_project() {
        let mut s = Studio::with_context(&egui::Context::default());
        s.video_start = Some(s.view.clone());
        let mut end = s.view.clone();
        end.translate(2., 0.);
        s.video_end = Some(end);
        s.view.re = Fixed::parse("999999").unwrap();
        let before = s.project_snapshot();
        assert!(before.camera_end.as_ref().unwrap().view().is_ok());
        s.reframe_move();
        let after = s.project_snapshot();
        let b = after.camera_end.as_ref().unwrap();
        assert!(b.view().is_ok(), "After reframe: {:?}", b.view());
    }

    #[test]
    fn end_only_capture_should_not_offer_a_noop_reframe() {
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.);
        let mut s = Studio::with_context(&ctx);
        s.video_end = Some(s.view.clone());
        s.pan_by(0.1, 0.);
        let q = s.video_request(None);
        assert_ne!(q.start.re, q.end.re);
        let draw = |s: &mut Studio, events| {
            headless(
                &ctx,
                egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(350., 900.),
                    )),
                    ..Default::default()
                },
                |ui| s.motion_controls(ui),
            )
        };
        let click = |pos| {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            vec![egui::Event::PointerMoved(pos), button(true), button(false)]
        };
        let at = label(&draw(&mut s, vec![]), "Animate camera").unwrap();
        draw(&mut s, click(at));
        let frame = draw(&mut s, vec![]);
        assert!(label(&frame, "Apply and play").is_some());
        if let Some(at) = label(&frame, "Reframe move here") {
            draw(&mut s, click(at));
            let after = s.video_request(None);
            assert!(
                q.start.re != after.start.re || q.end.re != after.end.re,
                "With only B pinned, start follows live so the computed offset is always zero"
            );
        }
    }

    #[test]
    fn two_frame_zoom_with_blend_should_have_some_visible_motion() {
        let mut s = Studio::with_context(&egui::Context::default());
        s.video_options.ping_pong = false;
        s.video_options.set_forward_frames(2);
        s.video_options.blend_frames = 1;
        s.video_options.colour_speed = 0.;
        s.motion.kind = Move::ZoomIn;
        s.apply_move();
        let q = s.video_request(None);
        assert!(
            (1..q.timing().frames()).any(|i| q.options.blend_weight(i) < 1.
                && q.geometry_at(q.timing().position(i)).0.zoom > q.start.zoom),
            "The only zoomed frame is completely replaced with frame zero"
        );
    }

    #[test]
    fn deep_reframe_preserves_relative_offset_and_focal_path_reversibility() {
        let mut s = Studio::with_context(&egui::Context::default());
        s.view.zoom = 190.;
        let mut b = s.view.clone();
        b.zoom = MAX_ZOOM;
        b.translate(1e-190, -1e-191);
        let dx = b.re.sub(&s.view.re);
        let dy = b.im.sub(&s.view.im);
        s.video_start = Some(s.view.clone());
        s.video_end = Some(b);
        s.pan_by(0.2, 0.1);
        s.reframe_move();
        let mut q = s.video_request(None);
        q.options.focal_path = true;
        assert_eq!(q.start.re, s.view.re);
        assert_eq!(q.end.re.sub(&q.start.re), dx);
        assert_eq!(q.end.im.sub(&q.start.im), dy);
        let v = q.camera_view(0.75);
        std::mem::swap(&mut q.start, &mut q.end);
        let w = q.camera_view(0.25);
        assert_eq!((v.re, v.im, v.zoom), (w.re, w.im, w.zoom));
    }
}

#[test]
fn linked_pans_move_selected_endpoints_atomically_and_undo_together() {
    let mut s = Studio::with_context(&egui::Context::default());
    s.view.zoom = 190.;
    s.colours.camera.axes[..3].copy_from_slice(&[72., -63., 2.5]);
    let original = s.view.clone();
    s.video_start = Some(original.clone());
    s.video_end = Some(View {
        zoom: 200.,
        ..original.clone()
    });
    s.follow_path = true;
    let prior = s.history_snapshot();
    s.linked_points = [false, true];
    assert!(s.pan_by(0.3, -0.2));
    assert_eq!(s.video_start.as_ref().unwrap().re, original.re);
    assert_eq!(s.video_end.as_ref().unwrap().im, s.view.im);
    assert_eq!(s.video_end.as_ref().unwrap().zoom, 200.);
    s.history.skip = false;
    s.history.observe(prior, &s.project_snapshot(), false);
    s.restore_edit(true);
    assert_eq!(s.view.im, original.im);
    assert_eq!(s.video_end.as_ref().unwrap().im, original.im);
    s.follow_path = true;
    s.linked_points = [true, true];
    s.set_pan_offsets(0.2, 0.1);
    assert_eq!(s.video_start.as_ref().unwrap().re, s.view.re);
    assert_eq!(s.video_end.as_ref().unwrap().im, s.view.im);
    s.view.zoom = 0.;
    s.colours.camera = Default::default();
    s.video_end.as_mut().unwrap().re = Fixed::parse("999999").unwrap();
    let saved = s.project_snapshot();
    assert!(!s.pan_by(0.5, 0.));
    assert!(s.project_snapshot() == saved);
}

#[cfg(test)]
mod test_link;

#[cfg(test)]
include!("motion/audit_link.rs");

#[cfg(test)]
include!("motion/audit_timing.rs");
