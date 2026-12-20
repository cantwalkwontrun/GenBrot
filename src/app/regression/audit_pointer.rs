#[cfg(test)]
mod p6audit_pointer {
    use super::*;
    use egui::{Event, Pos2, pos2, vec2};

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Default::default(),
        }
    }
    fn input(events: Vec<Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(500., 400.))),
            events,
            ..Default::default()
        }
    }
    fn canvas(ctx: &egui::Context, s: &mut Studio, events: Vec<Event>) {
        headless(ctx, input(events), |ui| {
            let (rect, response) =
                ui.allocate_exact_size(vec2(400., 300.), egui::Sense::click_and_drag());
            s.navigate_canvas(&response, rect);
        });
    }
    fn rail(ctx: &egui::Context, s: &mut Studio, events: Vec<Event>) -> Pos2 {
        let mut centre = Pos2::ZERO;
        headless(ctx, input(events), |ui| {
            ui.spacing_mut().slider_width = 280.;
            let left = ui.cursor().left();
            s.pan_control(ui, true);
            centre = pos2(left + 140., ui.min_rect().bottom() - 8.);
        });
        centre
    }
    fn wheel() -> Event {
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0., 40.),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Default::default(),
        }
    }
    #[test]
    fn full_drag_in_one_frame_matches_separate_press() {
        let run = |together| {
            let ctx = egui::Context::default();
            let mut s = Studio::with_context(&ctx);
            let a = pos2(100., 100.);
            let b = pos2(160., 115.);
            canvas(&ctx, &mut s, vec![Event::PointerMoved(a)]);
            if together {
                canvas(
                    &ctx,
                    &mut s,
                    vec![button(a, true), Event::PointerMoved(b), button(b, false)],
                );
            } else {
                canvas(&ctx, &mut s, vec![button(a, true)]);
                canvas(&ctx, &mut s, vec![Event::PointerMoved(b), button(b, false)]);
            }
            s.pan_offsets()
        };
        let separate = run(false);
        assert!((separate[0] + 0.2).abs() < 1e-10);
        assert_eq!(run(true), separate);
    }
    #[test]
    fn rail_click_release_hover_in_same_frame() {
        let run = |together| {
            let ctx = egui::Context::default();
            let mut s = Studio::with_context(&ctx);
            let centre = rail(&ctx, &mut s, vec![]);
            let a = centre + vec2(42., 0.);
            let b = centre + vec2(106., 0.);
            rail(&ctx, &mut s, vec![Event::PointerMoved(a)]);
            if together {
                rail(
                    &ctx,
                    &mut s,
                    vec![button(a, true), button(a, false), Event::PointerMoved(b)],
                );
            } else {
                rail(&ctx, &mut s, vec![button(a, true)]);
                rail(&ctx, &mut s, vec![button(a, false), Event::PointerMoved(b)]);
            }
            s.pan_offsets()
        };
        let separate = run(false);
        assert!(separate[0] > 0.1);
        assert_eq!(run(true), separate);
    }
    #[test]
    fn wheel_uses_position_at_scroll_not_later_hover() {
        let run = |together| {
            let ctx = egui::Context::default();
            let mut s = Studio::with_context(&ctx);
            s.appearance.smoothing_ms = 0;
            let a = pos2(100., 100.);
            let b = pos2(300., 100.);
            canvas(&ctx, &mut s, vec![Event::PointerMoved(a)]);
            if together {
                canvas(&ctx, &mut s, vec![wheel(), Event::PointerMoved(b)]);
            } else {
                canvas(&ctx, &mut s, vec![wheel()]);
                canvas(&ctx, &mut s, vec![Event::PointerMoved(b)]);
            }
            assert!(s.view.zoom > 0.);
            (s.view.zoom, s.view.re.to_f64())
        };
        assert_eq!(run(true), run(false));
    }
    #[test]
    fn opposing_rail_click_is_not_a_drag_across_centre() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        let centre = rail(&ctx, &mut s, vec![]);
        let click = |s: &mut Studio, p: Pos2| {
            rail(&ctx, s, vec![Event::PointerMoved(p), button(p, true)]);
            rail(&ctx, s, vec![button(p, false)]);
            s.pan_offsets()[0]
        };
        let a = click(&mut s, centre - vec2(80., 0.));
        let b = click(&mut s, centre + vec2(80., 0.));
        assert!(
            a < -0.5 && b > 0.5,
            "left click {a}, independent right click {b}"
        );
    }
    #[test]
    fn wheel_anchor_is_stable_through_deep_zoom() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        s.appearance.smoothing_ms = 0;
        s.appearance.wheel_percent = 100;
        let pointer = pos2(300., 100.);
        canvas(&ctx, &mut s, vec![Event::PointerMoved(pointer)]);
        let mut rect = egui::Rect::NOTHING;
        headless(&ctx, input(vec![]), |ui| {
            rect = ui
                .allocate_exact_size(vec2(400., 300.), egui::Sense::click_and_drag())
                .0;
        });
        let x = f64::from((pointer.x - rect.center().x) / rect.height());
        let original = s.view.re.add(&Fixed::from_f64(x * s.view.span()));
        for _ in 0..200 {
            canvas(&ctx, &mut s, vec![wheel()]);
        }
        let after = s.view.re.add(&Fixed::from_f64(x * s.view.span()));
        let drift =
            (after.sub(&original).to_f64() / s.view.span() * f64::from(rect.height())).abs();
        eprintln!(
            "stationary wheel at 10^{} drift {drift} canvas points",
            s.view.zoom
        );
        assert!(s.view.zoom > 19.9 && drift < 1.);
    }
}
