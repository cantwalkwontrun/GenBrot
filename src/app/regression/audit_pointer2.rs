#[cfg(test)]
mod p6audit_pointer2 {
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
    fn canvas(ctx: &egui::Context, s: &mut Studio, events: Vec<Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(500., 400.))),
            events,
            ..Default::default()
        };
        headless(ctx, input, |ui| {
            let (rect, response) =
                ui.allocate_exact_size(vec2(400., 300.), egui::Sense::click_and_drag());
            s.navigate_canvas(&response, rect);
        });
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
    fn scroll_outside_canvas_should_not_move_view_when_pointer_returns() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        s.appearance.smoothing_ms = 0;
        let outside = pos2(470., 100.);
        canvas(&ctx, &mut s, vec![Event::PointerMoved(outside)]);
        canvas(
            &ctx,
            &mut s,
            vec![wheel(), Event::PointerMoved(pos2(200., 100.))],
        );
        assert_eq!(s.view.zoom, 0., "scroll began outside preview");
    }
    #[test]
    fn rejected_cursor_zoom_should_not_silently_zoom_around_a_different_point() {
        let mut v = View {
            re: Fixed::parse("999999.95").unwrap(),
            ..Default::default()
        };
        let original = v.clone();
        let target = v.re.add(&Fixed::from_f64(0.25 * v.span()));
        v.zoom_at(1., 0.25, 0.);
        let off =
            v.re.add(&Fixed::from_f64(0.25 * v.span()))
                .sub(&target)
                .to_f64();
        assert!(
            v == original || off.abs() < 1e-12,
            "centre {}, zoom {}, anchor displaced {} view heights",
            v.re.to_f64(),
            v.zoom,
            off / v.span()
        );
    }
    #[test]
    fn two_drags_with_up_and_new_down_in_one_batch() {
        let run = |together| {
            let ctx = egui::Context::default();
            let mut s = Studio::with_context(&ctx);
            let (a, b, c, d) = (
                pos2(100., 100.),
                pos2(140., 100.),
                pos2(250., 100.),
                pos2(270., 100.),
            );
            canvas(&ctx, &mut s, vec![Event::PointerMoved(a)]);
            canvas(&ctx, &mut s, vec![button(a, true)]);
            canvas(&ctx, &mut s, vec![Event::PointerMoved(b)]);
            if together {
                canvas(
                    &ctx,
                    &mut s,
                    vec![button(b, false), Event::PointerMoved(c), button(c, true)],
                );
            } else {
                canvas(&ctx, &mut s, vec![button(b, false)]);
                canvas(&ctx, &mut s, vec![Event::PointerMoved(c), button(c, true)]);
            }
            canvas(&ctx, &mut s, vec![Event::PointerMoved(d)]);
            canvas(&ctx, &mut s, vec![button(d, false)]);
            s.pan_offsets()
        };
        let separate = run(false);
        assert!((separate[0] + 0.2).abs() < 1e-10);
        assert_eq!(run(true), separate, "wrong motion between successive drags");
    }
}
