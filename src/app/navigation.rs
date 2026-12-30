use super::{Studio, View};
use eframe::egui::{self, Color32, Event, MouseWheelUnit, Rect, TouchPhase, Vec2};

struct Zoom {
    target: f64,
    anchor: [f64; 2],
}

#[derive(Default)]
pub(super) struct Navigation {
    zoom: Option<Zoom>,
    panning: bool,
    hover: Option<egui::Pos2>,
    pub coordinates: [Option<egui::Pos2>; 2],
    pointer: Option<egui::Pos2>,
    last_view: Option<View>,
    // Track the camera through both asynchronous workers. An in-flight colour
    // job can finish after a newer geometry job has already completed.
    pub requested: Option<View>,
    pub rendered: Option<View>,
    pub colouring: Option<View>,
    pub displayed: Option<View>,
}

// Layer ownership requires a separate context lock. Copy just the gesture
// points, keeping press/move/release order even for a one-frame gesture.
enum Gesture {
    Press(egui::Pos2),
    Move(egui::Pos2),
    Release(egui::Pos2),
}

fn gestures(ctx: &egui::Context, motion: bool) -> Vec<Gesture> {
    ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|event| match *event {
                Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    ..
                } => Some(if pressed {
                    Gesture::Press(pos)
                } else {
                    Gesture::Release(pos)
                }),
                Event::PointerMoved(pos) if motion => Some(Gesture::Move(pos)),
                _ => None,
            })
            .collect()
    })
}

// egui reports zero drag_delta on release. Consume each position once,
// including motion before crossing the drag threshold and the final event.
pub(super) fn drag_step(response: &egui::Response, last: &mut Option<egui::Pos2>) -> Option<Vec2> {
    let ctx = &response.ctx;
    if cancelled(ctx) {
        *last = None;
        return None;
    }
    let mut total = None;
    for event in gestures(ctx, true) {
        match event {
            Gesture::Press(pos) => {
                *last = owns(response, pos).then_some(pos);
            }
            Gesture::Release(pos) => {
                if let Some(from) = last.take() {
                    *total.get_or_insert(Vec2::ZERO) += pos - from;
                }
            }
            Gesture::Move(pos) if last.is_some() => {
                if let Some(from) = last.replace(pos) {
                    *total.get_or_insert(Vec2::ZERO) += pos - from;
                }
            }
            _ => {}
        }
    }
    if !ctx.input(|i| i.pointer.primary_down()) {
        *last = None;
    }
    total
}

fn owns(r: &egui::Response, pos: egui::Pos2) -> bool {
    r.enabled() && r.interact_rect.contains(pos) && r.ctx.layer_id_at(pos) == Some(r.layer_id)
}

pub(super) fn cancelled(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        !i.focused
            || i.multi_touch().is_some()
            || i.key_pressed(egui::Key::Escape)
            || i.events.iter().any(|e| {
                matches!(
                    e,
                    Event::WindowFocused(false)
                        | Event::Touch {
                            phase: TouchPhase::Cancel,
                            ..
                        }
                )
            })
    })
}

pub(super) fn pressed_at(r: &egui::Response) -> Option<egui::Pos2> {
    let pos = r.ctx.input(|i| {
        i.events.iter().rev().find_map(|event| match event {
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } => Some(*pos),
            _ => None,
        })
    })?;
    owns(r, pos).then_some(pos)
}

// DragValue normally consumes frame deltas. Anchor the frame number to
// the press instead, so a final move delivered with button-up is retained.
pub(super) fn frame_drag(r: &egui::Response, initial: u32, value: &mut u32, max: u32) -> bool {
    let id = r.id.with("frame-origin");
    let ctx = &r.ctx;
    if cancelled(ctx) {
        ctx.data_mut(|d| d.remove::<(egui::Pos2, u32)>(id));
        *value = initial;
        return false;
    }
    if let Some(pos) = pressed_at(r) {
        ctx.data_mut(|d| d.insert_temp(id, (pos, initial)));
    }
    let end = release_position(ctx);
    let down = ctx.input(|i| i.pointer.primary_down());
    let origin = ctx.data_mut(|d| {
        let origin = d.get_temp::<(egui::Pos2, u32)>(id);
        if end.is_some() || !down {
            d.remove::<(egui::Pos2, u32)>(id);
        }
        origin
    });
    if let Some((start, n)) = origin
        && let Some(pos) = end.or_else(|| ctx.pointer_interact_pos())
    {
        let delta = pos - start;
        *value =
            (n as i64 + ((delta.x - delta.y) * 0.25).round() as i64).clamp(1, max as i64) as u32;
    }
    *value != initial
}

pub(super) fn release_position(ctx: &egui::Context) -> Option<egui::Pos2> {
    ctx.input(|i| {
        i.events.iter().find_map(|e| match e {
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            } => Some(*pos),
            _ => None,
        })
    })
}

// A slider normally uses the last hover position, even when that event
// followed button-up. Match egui's circular handle geometry on release.
pub(super) fn rail(
    ui: &mut egui::Ui,
    previous: f64,
    range: std::ops::RangeInclusive<f64>,
    active: bool,
) -> (egui::Response, f64) {
    let mut value = previous;
    let cancel = cancelled(ui.ctx());
    if cancel {
        ui.ctx().stop_dragging();
    }
    let r = ui.add(
        egui::Slider::new(&mut value, range.clone())
            .handle_shape(egui::style::HandleShape::Circle)
            .clamping(egui::SliderClamping::Edits)
            .show_value(false)
            .smart_aim(false),
    );
    let mut captured = active;
    let mut release = None;
    for event in gestures(ui.ctx(), false) {
        match event {
            Gesture::Press(pos) => {
                captured = owns(&r, pos);
                release = None;
            }
            Gesture::Release(pos) if captured => {
                release = Some(pos);
                captured = false;
            }
            _ => {}
        }
    }
    if !r.enabled()
        || cancel
        || (r.interact_pointer_pos().is_some()
            && !active
            && !ui.input(|i| i.pointer.primary_pressed()))
    {
        value = previous;
    } else if let Some(end) = release {
        let track = r.rect.x_range().shrink(r.rect.height() / 2.5);
        let t = egui::remap_clamp(end.x, track, 0.0..=1.0);
        value = egui::lerp(range, f64::from(t));
    }
    (r, value)
}

fn same_camera(a: &View, b: &View) -> bool {
    a.zoom == b.zoom && a.re == b.re && a.im == b.im
}

impl Navigation {
    pub fn moving(&self) -> bool {
        self.panning || self.zoom.is_some()
    }

    fn push(&mut self, current: f64, delta: f64, limit: f64, anchor: [f64; 2]) {
        if delta == 0. || !delta.is_finite() {
            return;
        }
        let previous = self.zoom.as_ref().map_or(current, |z| z.target);
        let target = (previous + delta).clamp(0., limit);
        self.zoom = (target != current).then_some(Zoom { target, anchor });
    }

    fn advance(&mut self, view: &mut View, dt: f32, limit: f64, smoothing_ms: u16) -> bool {
        let Some(zoom) = &self.zoom else {
            return false;
        };
        // Exponential easing in log zoom keeps speed independent of depth and
        // frame rate. Finish exactly on the target so a full render can start.
        let target = zoom.target.min(limit);
        let remaining = target - view.zoom;
        let dt = f64::from(dt).clamp(0.001, 0.05);
        let next = if smoothing_ms == 0 {
            target
        } else {
            target - remaining * (-1000. * dt / f64::from(smoothing_ms)).exp()
        };
        let done = (target - next).abs() < 0.0001;
        let old = view.zoom;
        view.zoom_at(
            if done { target } else { next },
            zoom.anchor[0],
            zoom.anchor[1],
        );
        if done || view.zoom == old {
            self.zoom = None;
        }
        view.zoom != old
    }
}

// Use only new events. Reading egui's decaying scroll delta would continuously
// move the anchor as the pointer leaves the canvas or passes over a side panel.
fn scroll_events(
    response: &egui::Response,
    hover: &mut Option<egui::Pos2>,
) -> Vec<(egui::Pos2, f64)> {
    let ctx = &response.ctx;
    let line = ctx.options(|o| o.input_options.line_scroll_speed);
    let mut out = Vec::new();
    ctx.input(|i| {
        for event in &i.events {
            let delta = match event {
                Event::PointerMoved(pos) | Event::PointerButton { pos, .. } => {
                    *hover = Some(*pos);
                    continue;
                }
                Event::PointerGone => {
                    *hover = None;
                    continue;
                }
                Event::MouseWheel {
                    unit,
                    delta,
                    phase: TouchPhase::Move,
                    modifiers,
                    ..
                } if !modifiers.shift => {
                    let points = match unit {
                        MouseWheelUnit::Point => 1.,
                        MouseWheelUnit::Line => line,
                        MouseWheelUnit::Page => i.viewport_rect().height(),
                    };
                    f64::from(points * delta.y) * 0.0025
                }
                Event::Zoom(factor) if *factor > 0. => f64::from(*factor).log10(),
                _ => 0.,
            };
            if delta != 0.
                && let Some(pos) = *hover
            {
                out.push((pos, delta));
            }
        }
    });
    out.retain(|(pos, _)| owns(response, *pos));
    out
}

// Draw the previous pixels in their current position until a new render lands.
// Subtract the fixed-point centres before conversion, even at 10^200 zoom.
fn project_frame(rect: Rect, source: &View, target: &View) -> Rect {
    let span = target.span();
    let scale = source.span() / span;
    let [dx, dy] = source.lens.inverse(
        source.re.sub(&target.re).to_f64() / span,
        source.im.sub(&target.im).to_f64() / span,
    );
    let shift = Vec2::new(dx as f32, -dy as f32);
    if !(0.001..=1e5).contains(&scale) || !shift.is_finite() {
        return rect;
    }
    Rect::from_center_size(
        rect.center() + shift * rect.height(),
        rect.size() * scale as f32,
    )
}

impl Studio {
    pub(super) fn tiles_match_view(&self) -> bool {
        !self.timeline.preview
            && self.navigation.requested.as_ref().is_some_and(|v| {
                same_camera(v, &self.view) && v.lens == self.colours.camera.lens(None)
            })
    }

    pub(super) fn stop_navigation(&mut self) {
        self.navigation.pointer = None;
        self.navigation.zoom = None;
        self.navigation.panning = false;
    }

    pub(super) fn zoom_from_centre(&mut self, step: f64) {
        if self.path_overlay.open {
            self.view
                .zoom_at((self.view.zoom + step).clamp(0., self.zoom_limit()), 0., 0.);
            self.reset_pan_sliders();
            self.needs_render = true;
            return;
        }
        self.navigation
            .push(self.view.zoom, step, self.zoom_limit(), [0., 0.]);
    }

    pub(super) fn navigate_canvas(&mut self, response: &egui::Response, rect: Rect) {
        let ctx = &response.ctx;
        let wheels = scroll_events(response, &mut self.navigation.hover);
        if self.timeline.preview
            || !ctx.input(|i| i.focused)
            || !rect.is_positive()
            || self.was_minimized
            || self.project_modal_open()
            || self.checked.is_some()
            || self.mapping.is_some()
        {
            self.stop_navigation();
            self.navigation.last_view = None;
            return;
        }
        // A preset, typed coordinate, camera slider or undo takes precedence.
        if self
            .navigation
            .last_view
            .as_ref()
            .is_some_and(|old| !same_camera(old, &self.view))
            || self.history.skip
            || (self.navigation.pointer.is_none() && ctx.input(|i| i.pointer.any_pressed()))
        {
            self.stop_navigation();
            self.navigation.last_view = None;
        }
        self.navigation.panning = false;
        let touch = ctx.input(|i| i.multi_touch());
        if let Some(delta) = drag_step(response, &mut self.navigation.pointer) {
            self.navigation.zoom = None;

            if delta != Vec2::ZERO {
                let height = f64::from(rect.height());
                self.navigation.panning =
                    self.pan_by(-f64::from(delta.x) / height, f64::from(delta.y) / height);
            }
        } else {
            let events = if let Some(touch) = touch {
                if response.contains_pointer() {
                    vec![(touch.center_pos, f64::from(touch.zoom_delta).log10())]
                } else {
                    vec![]
                }
            } else {
                wheels
            };
            for (pos, delta) in events {
                let offset = (pos - rect.center()) / rect.height();
                self.navigation.push(
                    self.view.zoom,
                    delta * f64::from(self.appearance.wheel_percent) / 100.,
                    self.zoom_limit(),
                    self.colours
                        .camera
                        .lens(None)
                        .map(f64::from(offset.x), -f64::from(offset.y)),
                );
            }
        }
        let limit = self.zoom_limit();
        let changed = self.navigation.advance(
            &mut self.view,
            ctx.input(|i| i.stable_dt),
            limit,
            self.appearance.smoothing_ms,
        );
        if changed || self.navigation.panning {
            self.navigation.last_view = Some(self.view.clone());
            if changed {
                self.reset_pan_sliders();
                self.needs_render = true;
                self.sync_coordinates_if_clean();
            }
            ctx.request_repaint();
        }
    }

    pub(super) fn paint_canvas(&self, ui: &egui::Ui, rect: Rect) {
        let Some(texture) = self.texture.as_ref() else {
            return;
        };
        let image_rect = match (&self.navigation.last_view, &self.navigation.displayed) {
            (Some(_), Some(source))
                if !self.timeline.preview
                    && (self.appearance.fast_motion || source.zoom == self.view.zoom)
                    && !same_camera(source, &self.view)
                    && source.lens == self.colours.camera.lens(None) =>
            {
                let target = project_frame(rect, source, &self.view);
                let max_scale = if self.appearance.fast_motion {
                    1.5
                } else {
                    1.0
                };
                if target.intersects(rect)
                    && target.width() <= rect.width() * max_scale
                    && target.width() >= rect.width() * 0.7
                {
                    target
                } else {
                    rect
                }
            }
            _ => rect,
        };
        ui.painter().with_clip_rect(rect).image(
            texture.id(),
            image_rect,
            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
            Color32::WHITE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    fn frame(ctx: &egui::Context, studio: &mut Studio, events: Vec<Event>) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1024., 720.),
            )),
            events,
            ..Default::default()
        };
        crate::app::headless(ctx, input, |ui| studio.draw(ui));
    }

    fn wheel(delta: f32) -> Event {
        Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: egui::vec2(0., delta),
            phase: TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn eased_wheel_settles_at_full_size_with_one_undo() {
        let ctx = egui::Context::default();
        let mut studio = Studio::with_context(&ctx);
        let pos = egui::pos2(607., 330.);
        frame(&ctx, &mut studio, vec![Event::PointerMoved(pos)]);
        let original_size = studio.render_size;
        let original = studio.view.clone();
        let delta = f64::from(ctx.options(|o| o.input_options.line_scroll_speed)) * 0.0025;
        frame(&ctx, &mut studio, vec![wheel(1.)]);
        assert!(studio.view.zoom > 0. && studio.view.zoom < delta);
        assert!(studio.fast_preview);
        assert_eq!(studio.render_size, original_size);
        let initial = studio.view.clone();
        frame(
            &ctx,
            &mut studio,
            vec![Event::PointerMoved(egui::pos2(4., 16.))],
        );
        for _ in 0..40 {
            if !studio.navigation.moving() {
                break;
            }
            frame(&ctx, &mut studio, vec![]);
        }
        assert_eq!(studio.view.zoom, delta);
        assert!(!studio.fast_preview);
        assert_eq!(studio.render_size, original_size);
        let initial_anchor =
            initial.re.sub(&original.re).to_f64() / (original.span() - initial.span());
        let final_anchor =
            studio.view.re.sub(&original.re).to_f64() / (original.span() - studio.view.span());
        assert!((initial_anchor - final_anchor).abs() < 1e-12);
        studio.restore_edit(true);
        assert!(same_camera(&original, &studio.view));
        assert!(!studio.history.can_undo());
    }

    #[test]
    fn minimum_zoom_and_stationary_drag_do_not_restart_rendering() {
        let ctx = egui::Context::default();
        let mut studio = Studio::with_context(&ctx);
        let pos = egui::pos2(607., 330.);
        frame(&ctx, &mut studio, vec![Event::PointerMoved(pos)]);
        let first = studio.generation.load(Ordering::Relaxed);
        frame(&ctx, &mut studio, vec![wheel(-1.)]);
        assert_eq!(studio.generation.load(Ordering::Relaxed), first);
        frame(
            &ctx,
            &mut studio,
            vec![Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        frame(
            &ctx,
            &mut studio,
            vec![Event::PointerMoved(pos + egui::vec2(21., 14.))],
        );
        assert!(studio.navigation.moving());
        frame(&ctx, &mut studio, vec![]);
        let settled = studio.generation.load(Ordering::Relaxed);
        assert!(settled > first);
        frame(&ctx, &mut studio, vec![]);
        assert_eq!(studio.generation.load(Ordering::Relaxed), settled);
    }

    fn button(pos: egui::Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn preview_drag_tracks_both_rails_after_release_and_undo() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        s.quality = 0.25;
        s.colours.camera.axes[..3].copy_from_slice(&[64., -32., 1.8]);
        let original = s.view.clone();
        let a = egui::pos2(607., 330.);
        let b = a + egui::vec2(38., 19.);
        frame(&ctx, &mut s, vec![Event::PointerMoved(a)]);
        frame(&ctx, &mut s, vec![button(a, true)]);
        frame(&ctx, &mut s, vec![Event::PointerMoved(b)]);
        let offsets = s.pan_offsets();
        assert!(offsets[0] < 0. && offsets[1] > 0.);
        assert!((offsets[0] + 2. * offsets[1]).abs() < 1e-12);
        frame(&ctx, &mut s, vec![button(b, false)]);
        frame(&ctx, &mut s, vec![]);
        assert_eq!(s.pan_offsets(), offsets);
        assert!(!s.preview_moving());
        let moved = s.view.clone();
        let q = s.video_request(None);
        assert!(same_camera(&q.start, &moved));
        assert_eq!(s.coordinate_re, Studio::coordinate_text(&moved.re));
        s.restore_edit(true);
        assert!(same_camera(&s.view, &original));
        assert_eq!(s.pan_offsets(), [0.; 2]);
        s.restore_edit(false);
        assert!(same_camera(&s.view, &moved));
        assert_eq!(s.pan_offsets(), offsets);
    }

    #[test]
    fn pan_rails_keep_the_other_axis_and_reproject_under_lens_changes() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        s.view.zoom = 186.;
        s.colours.camera.axes[..3].copy_from_slice(&[73., -21., 1.3]);
        let origin = s.view.clone();
        s.video_start = Some(origin.clone());
        s.pan_by(-0.37, 0.26);
        let draw = |s: &mut Studio, events| {
            let mut mid = egui::Pos2::ZERO;
            crate::app::headless(
                &ctx,
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.spacing_mut().slider_width = 280.;
                    let left = ui.cursor().left();
                    s.pan_control(ui, true);
                    mid = egui::pos2(left + 140., ui.min_rect().bottom() - 8.);
                    s.pan_control(ui, false);
                },
            );
            mid
        };
        let mid = draw(&mut s, vec![]);
        let left = mid - egui::vec2(85., 0.);
        draw(&mut s, vec![Event::PointerMoved(left), button(left, true)]);
        draw(&mut s, vec![button(left, false)]);
        draw(&mut s, vec![]);
        let [x, y] = s.pan_offsets();
        assert!(x < -0.5 && (y - 0.26).abs() < 1e-12);
        assert!(s.pan_drag.is_none());
        draw(&mut s, vec![Event::PointerMoved(mid), button(mid, true)]);
        draw(&mut s, vec![button(mid, false)]);
        let [x, y] = s.pan_offsets();
        assert_eq!(x, 0.);
        assert!((y - 0.26).abs() < 1e-12);
        let panned = s.view.clone();
        s.colours.camera.axes[..3].copy_from_slice(&[-10., 10., 2.]);
        draw(&mut s, vec![]);
        assert!(same_camera(&s.view, &panned));
        let [x, y] = s.pan_offsets();
        assert!(x.abs() > 0.1);
        let [re, im] = s.colours.camera.lens(None).map(x, y);
        assert!((re - panned.re.sub(&origin.re).to_f64() / origin.span()).abs() < 1e-12);
        assert!((im - panned.im.sub(&origin.im).to_f64() / origin.span()).abs() < 1e-12);
        assert!(same_camera(&s.video_request(None).start, &origin));
        s.set_pan_offsets(0., 0.);
        assert!(same_camera(&s.view, &origin));
    }

    #[test]
    fn pan_limit_keeps_the_previous_valid_position() {
        let mut s = Studio::with_context(&egui::Context::default());
        s.view.re = crate::fixed::Fixed::parse("999999").unwrap();
        s.pan_by(0.125, 0.25);
        let before = s.view.clone();
        s.set_pan_offsets(1., 0.25);
        assert!(same_camera(&before, &s.view));
    }

    #[test]
    fn long_pans_remain_editable_and_rebasing_does_not_move_the_view() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        for _ in 0..12 {
            s.pan_by(0.5, -0.25);
        }
        let moved = s.view.clone();
        crate::app::headless(&ctx, Default::default(), |ui| {
            s.pan_control(ui, true);
            s.pan_control(ui, false);
        });
        assert!(same_camera(&s.view, &moved));
        let [x, y] = s.pan_offsets();
        assert!((x - 6.).abs() < 1e-12 && (y + 3.).abs() < 1e-12);
        s.reset_pan_sliders();
        assert!(same_camera(&s.view, &moved));
        assert_eq!(s.pan_offsets(), [0.; 2]);
        s.pan_by(0.25, 0.);
        s.set_pan_offsets(0., 0.);
        assert!(same_camera(&s.view, &moved));
    }

    #[test]
    fn zoom_reprojection_holds_the_cursor_at_deep_precision() {
        let mut navigation = Navigation::default();
        let mut source = crate::app::deep_preset();
        let mut camera = crate::cinema::Camera::default();
        camera.axes[..3].copy_from_slice(&[72., -34., 1.3]);
        source.lens = camera.lens(None);
        let mut target = source.clone();
        let rect = Rect::from_min_size(egui::pos2(45., 12.), egui::vec2(720., 480.));
        let offset = egui::vec2(0.21, 0.3);
        let anchor = rect.center() + offset * rect.height();
        navigation.push(
            source.zoom,
            0.8,
            200.,
            source.lens.map(f64::from(offset.x), -f64::from(offset.y)),
        );
        for _ in 0..64 {
            navigation.advance(&mut target, 1. / 120., 200., 36);
            let image = project_frame(rect, &source, &target);
            assert!((image.center() + offset * image.height()).distance(anchor) < 0.001);
        }
        assert_eq!(source.re.to_f64(), target.re.to_f64());
        assert_ne!(source.re, target.re);
        assert_eq!(target.zoom, source.zoom + 0.8);
    }

    #[test]
    fn pinch_and_wheel_combine_and_camera_replacement_stops_motion() {
        let ctx = egui::Context::default();
        let mut studio = Studio::with_context(&ctx);
        frame(
            &ctx,
            &mut studio,
            vec![Event::PointerMoved(egui::pos2(607., 330.))],
        );
        frame(&ctx, &mut studio, vec![Event::Zoom(2.), wheel(1.)]);
        assert!(studio.navigation.zoom.as_ref().unwrap().target > 2f64.log10());
        studio.view.zoom = 3.25;
        frame(&ctx, &mut studio, vec![]);
        assert_eq!(studio.view.zoom, 3.25);
        assert!(!studio.navigation.moving());
        studio.zoom_from_centre(0.1);
        studio.stop_navigation();
        frame(&ctx, &mut studio, vec![]);
        assert_eq!(studio.view.zoom, 3.25);
    }
}
