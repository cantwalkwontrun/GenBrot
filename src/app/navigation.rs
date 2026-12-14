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
    last_view: Option<View>,
    // Track the camera through both asynchronous workers. An in-flight colour
    // job can finish after a newer geometry job has already completed.
    pub requested: Option<View>,
    pub rendered: Option<View>,
    pub colouring: Option<View>,
    pub displayed: Option<View>,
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
        view.zoom_at(
            if done { target } else { next },
            zoom.anchor[0],
            zoom.anchor[1],
        );
        if done {
            self.zoom = None;
        }
        remaining != 0.
    }
}

// Use only new events. Reading egui's decaying scroll delta would continuously
// move the anchor as the pointer leaves the canvas or passes over a side panel.
fn scroll_delta(input: &egui::InputState, line: f32) -> f64 {
    input
        .events
        .iter()
        .map(|event| match event {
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
                    MouseWheelUnit::Page => input.viewport_rect().height(),
                };
                f64::from(points * delta.y) * 0.0025
            }
            Event::Zoom(factor) if *factor > 0. => f64::from(*factor).log10(),
            _ => 0.,
        })
        .sum()
}

// Draw the previous pixels in their current position until a new render lands.
// Subtract the fixed-point centres before conversion, even at 10^200 zoom.
fn project_frame(rect: Rect, source: &View, target: &View) -> Rect {
    let span = target.span();
    let scale = source.span() / span;
    let shift = Vec2::new(
        (source.re.sub(&target.re).to_f64() / span) as f32,
        (target.im.sub(&source.im).to_f64() / span) as f32,
    );
    if !(0.001..=1e5).contains(&scale) || !shift.is_finite() {
        return rect;
    }
    Rect::from_center_size(
        rect.center() + shift * rect.height(),
        rect.size() * scale as f32,
    )
}

impl Studio {
    pub(super) fn stop_navigation(&mut self) {
        self.navigation.zoom = None;
        self.navigation.panning = false;
    }

    pub(super) fn zoom_from_centre(&mut self, step: f64) {
        self.navigation
            .push(self.view.zoom, step, self.zoom_limit(), [0., 0.]);
    }

    pub(super) fn navigate_canvas(&mut self, response: &egui::Response, rect: Rect) {
        let ctx = &response.ctx;
        if self.timeline.preview
            || !rect.is_positive()
            || self.was_minimized
            || self.prompt.is_some()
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
            || ctx.input(|i| i.pointer.any_pressed() || !i.focused)
        {
            self.stop_navigation();
            self.navigation.last_view = None;
        }
        self.navigation.panning = false;
        let touch = ctx.input(|i| i.multi_touch());
        if response.dragged() && touch.is_none() {
            self.navigation.zoom = None;
            let delta = response.drag_delta();
            if delta != Vec2::ZERO {
                let step = self.view.span() / f64::from(rect.height());
                self.view
                    .translate(-f64::from(delta.x) * step, f64::from(delta.y) * step);
                self.navigation.panning = true;
            }
        } else if response.hovered() || (touch.is_some() && response.contains_pointer()) {
            let line = ctx.options(|o| o.input_options.line_scroll_speed);
            let event = if let Some(touch) = touch {
                Some((touch.center_pos, f64::from(touch.zoom_delta).log10()))
            } else {
                ctx.pointer_hover_pos()
                    .map(|pos| (pos, ctx.input(|i| scroll_delta(i, line))))
            };
            if let Some((pos, delta)) = event {
                let offset = (pos - rect.center()) / rect.height();
                self.navigation.push(
                    self.view.zoom,
                    delta * f64::from(self.appearance.wheel_percent) / 100.,
                    self.zoom_limit(),
                    [f64::from(offset.x), -f64::from(offset.y)],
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
            self.reset_pan_sliders();
            self.needs_render = true;
            self.sync_coordinates_if_clean();
            ctx.request_repaint();
        }
    }

    pub(super) fn paint_canvas(&self, ui: &egui::Ui, rect: Rect) {
        let Some(texture) = self.texture.as_ref() else {
            return;
        };
        let image_rect = match (&self.navigation.last_view, &self.navigation.displayed) {
            (Some(_), Some(source)) if !same_camera(source, &self.view) => {
                project_frame(rect, source, &self.view)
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
        assert!((421..=960).contains(&studio.render_size.0.max(studio.render_size.1)));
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

    #[test]
    fn zoom_reprojection_holds_the_cursor_at_deep_precision() {
        let mut navigation = Navigation::default();
        let source = crate::app::deep_preset();
        let mut target = source.clone();
        let rect = Rect::from_min_size(egui::pos2(45., 12.), egui::vec2(720., 480.));
        let offset = egui::vec2(0.21, 0.3);
        let anchor = rect.center() + offset * rect.height();
        navigation.push(
            source.zoom,
            0.8,
            200.,
            [f64::from(offset.x), -f64::from(offset.y)],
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
