#[cfg(test)]
mod p6audit_path {
    use super::*;
    fn draw(
        ctx: &egui::Context,
        s: &mut Studio,
        rect: Rect,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        headless(
            ctx,
            egui::RawInput {
                screen_rect: Some(rect),
                events,
                ..Default::default()
            },
            |ui| s.paint_path(ui, rect),
        )
    }
    fn handle(frame: &egui::FullOutput, label: &str) -> Pos2 {
        frame
            .shapes
            .iter()
            .find_map(|sh| match &sh.shape {
                egui::Shape::Text(t) if t.galley.job.text == label => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()).center())
                }
                _ => None,
            })
            .unwrap()
    }
    fn button(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Default::default(),
        }
    }
    fn canvas(h: f32) -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(500., h))
    }
    #[test]
    fn visible_handle_is_attached_to_true_endpoint() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        s.path_overlay.open = true;
        let rect = canvas(320.);
        let mut b = s.view.clone();
        let scale = b.span() / 320.;
        assert!(b.translate(0., 142. * scale));
        let end = pos2(250., 18.);
        assert!(rect.contains_rect(Rect::from_center_size(end, vec2(31., 31.))));
        s.video_end = Some(b);
        let frame = draw(&ctx, &mut s, rect, vec![]);
        let mark = handle(&frame, "B");
        let line = segment(&s.view, &s.view, s.video_end.as_ref().unwrap(), rect).unwrap();
        let gap = mark.distance(end);
        assert!(
            gap <= 15.5,
            "true visible B {end:?} outside its own hit target, mark={mark:?}, line={line:?}, offset {gap:.1} pt"
        );
    }
    #[test]
    fn deep_clipping_keeps_the_fixed_point_midpoint() {
        let base = View {
            zoom: 40.,
            ..Default::default()
        };
        let rect = canvas(320.);
        let mut a = base.clone();
        let mut b = base.clone();
        assert!(a.translate(-1., -1.) && b.translate(1., 1.));
        let shift = base.span() / 4.;
        assert!(a.translate(0., shift) && b.translate(0., shift));
        let midpoint = base.interpolate(&base, 0.5);
        let true_mid = screen(&midpoint, &a.interpolate(&b, 0.5), rect);
        assert!(true_mid.distance(pos2(250., 80.)) < 0.01);
        let [x, y] = segment(&base, &a, &b, rect).unwrap();
        let d = y - x;
        let nearest = x + d * ((true_mid - x).dot(d) / d.length_sq()).clamp(0., 1.);
        let err = nearest.distance(true_mid);
        assert!(
            err < 1.,
            "10^40 midpoint {true_mid:?} misses clipped line {x:?} to {y:?} by {err:.2} pt"
        );
    }
    #[test]
    fn legal_return_clears_path_blocked_notice() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        s.path_overlay.open = true;
        s.view.re = crate::fixed::Fixed::parse("999999.9").unwrap();
        let rect = canvas(320.);
        let at = handle(&draw(&ctx, &mut s, rect, vec![]), "B");
        draw(
            &ctx,
            &mut s,
            rect,
            vec![egui::Event::PointerMoved(at), button(at, true)],
        );
        draw(
            &ctx,
            &mut s,
            rect,
            vec![egui::Event::PointerMoved(at + vec2(80., 0.))],
        );
        assert!(s.path_overlay.blocked.is_some());
        let back = at - vec2(60., 0.);
        draw(&ctx, &mut s, rect, vec![egui::Event::PointerMoved(back)]);
        draw(&ctx, &mut s, rect, vec![button(back, false)]);
        assert!(s.video_end.is_some() && s.video_start.is_some());
        let b = s.video_end.as_ref().unwrap().re.to_f64();
        assert!((b - 999999.3).abs() < 1e-7);
        assert!(
            !s.project_files.status.contains("No captures changed"),
            "B committed at {b:.1} but status still says {}",
            s.project_files.status
        );
    }
    #[test]
    fn path_handle_should_not_hide_beneath_done_on_short_canvas() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        s.path_overlay.open = true;
        let rect = canvas(100.);
        let mut b = s.view.clone();
        let scale = b.span() / 100.;
        assert!(b.translate(214. * scale, 25. * scale));
        s.video_end = Some(b);
        let frame = draw(&ctx, &mut s, rect, vec![]);
        let mark = handle(&frame, "B");
        let done = handle(&frame, "Done");
        assert!(
            mark.distance(done) >= 15.5,
            "B centre {mark:?} covered by Done button label at {done:?}"
        );
    }
    fn artwork(ctx: &egui::Context, s: &mut Studio, events: Vec<egui::Event>) -> egui::FullOutput {
        headless(
            ctx,
            egui::RawInput {
                screen_rect: Some(canvas(460.)),
                events,
                ..Default::default()
            },
            |ui| {
                s.messages(ui);
                s.artwork(ui);
            },
        )
    }
    #[test]
    fn zoom_button_works_in_path_editor() {
        let run = |open: bool| {
            let ctx = egui::Context::default();
            let mut s = Studio::with_context(&ctx);
            s.quality = 0.25;
            s.appearance.smoothing_ms = 0;
            s.path_overlay.open = open;
            artwork(&ctx, &mut s, vec![]);
            let at = handle(&artwork(&ctx, &mut s, vec![]), "+");
            artwork(
                &ctx,
                &mut s,
                vec![egui::Event::PointerMoved(at), button(at, true)],
            );
            artwork(&ctx, &mut s, vec![button(at, false)]);
            artwork(&ctx, &mut s, vec![]);
            s.view.zoom
        };
        let live = run(false);
        let editing = run(true);
        assert!(live > 0., "positive control failed");
        assert_eq!(
            live, editing,
            "identical + button clicked, zoom exp {live} in live view and {editing} with path editing open"
        );
    }
    #[test]
    fn blocked_notice_should_not_change_drag_scale() {
        let run = |blocked: bool| {
            let ctx = egui::Context::default();
            let mut s = Studio::with_context(&ctx);
            s.quality = 0.25;
            s.path_overlay.open = true;
            s.view.re = crate::fixed::Fixed::parse("999999.9").unwrap();
            artwork(&ctx, &mut s, vec![]);
            let at = handle(&artwork(&ctx, &mut s, vec![]), "B");
            artwork(
                &ctx,
                &mut s,
                vec![egui::Event::PointerMoved(at), button(at, true)],
            );
            if blocked {
                artwork(
                    &ctx,
                    &mut s,
                    vec![egui::Event::PointerMoved(at + vec2(80., 0.))],
                );
                artwork(&ctx, &mut s, vec![]);
                assert!(s.path_overlay.blocked.is_some());
            }
            let to = at - vec2(60., 0.);
            artwork(&ctx, &mut s, vec![egui::Event::PointerMoved(to)]);
            artwork(&ctx, &mut s, vec![button(to, false)]);
            s.video_end.as_ref().unwrap().re.to_f64()
        };
        let direct = run(false);
        let detour = run(true);
        assert_eq!(
            direct, detour,
            "same 60-point drag from same origin, direct B={direct}, B after blocked motion={detour}"
        );
    }
}
