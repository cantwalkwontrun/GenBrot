use super::*;

fn draw(ctx: &egui::Context, s: &mut Studio, events: Vec<egui::Event>) -> egui::FullOutput {
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(500., 320.));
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

fn button(pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: Default::default(),
    }
}
fn handle(frame: &egui::FullOutput, label: &str) -> Pos2 {
    frame
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.job.text == label => {
                Some(t.galley.rect.translate(t.pos.to_vec2()).center())
            }
            _ => None,
        })
        .unwrap()
}
fn drag_b(ctx: &egui::Context, s: &mut Studio, by: Vec2) -> (Pos2, Pos2) {
    s.path_overlay.open = true;
    let at = handle(&draw(ctx, s, vec![]), "B");
    draw(
        ctx,
        s,
        vec![egui::Event::PointerMoved(at), button(at, true)],
    );
    let to = at + by;
    draw(ctx, s, vec![egui::Event::PointerMoved(to)]);
    let moved = handle(&draw(ctx, s, vec![]), "B");
    draw(ctx, s, vec![button(to, false)]);
    (to, moved)
}

#[test]
fn rejected_drag_keeps_live_path_implicit() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.view.re = crate::fixed::Fixed::parse("999999.9").unwrap();
    s.view.zoom = 0.;
    assert!(s.video_start.is_none() && s.video_end.is_none());
    drag_b(&ctx, &mut s, vec2(80., 0.));
    assert_eq!(s.video_request(None).end.re, s.view.re);
    assert!(
        s.video_start.is_none() && s.video_end.is_none(),
        "an impossible move at the coordinate limit silently pinned A and B"
    );
}

#[test]
fn precise_coordinate_conflict_does_not_pin_stale_live_centre() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.coordinate_dirty = true;
    s.coordinate_conflict = true;
    s.coordinate_re = "1.234".into();
    drag_b(&ctx, &mut s, vec2(80., 0.));
    assert!(s.coordinate_dirty && s.coordinate_conflict);
    assert!(
        s.video_start.is_none() && s.video_end.is_none(),
        "path drag captured a stale centre during an unresolved precise coordinate edit"
    );
}

#[test]
fn first_left_drag_of_coincident_b_stays_under_pointer() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    let (pointer, handle) = drag_b(&ctx, &mut s, vec2(-8., 0.));
    assert!(s.video_end.is_some());
    assert!(
        pointer.distance(handle) <= 15.5,
        "B jumped outside hit target: {pointer:?} versus {handle:?}"
    );
}

#[test]
fn short_canvas_retains_visible_points() {
    let base = View::default();
    let mut end = base.clone();
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(500., 96.));
    assert!(end.translate(base.span(), base.span() / 12.));
    let projected = screen(&base, &end, rect);
    assert!(
        projected.distance(rect.center() + vec2(96., -8.)) < 1.,
        "fully visible endpoint collapsed to {projected:?}"
    );
}

#[test]
fn line_tracks_midpoint_of_partially_clipped_path() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    let mut start = s.view.clone();
    let mut end = s.view.clone();
    let step = start.span() / 320.;
    assert!(start.translate(-100. * step, 100. * step));
    assert!(end.translate(500. * step, 100. * step));
    s.video_start = Some(start);
    s.video_end = Some(end);
    let frame = draw(&ctx, &mut s, vec![]);
    let mid = s
        .video_request(None)
        .geometry_at(crate::timeline::Position::from_fraction(0.5))
        .0;
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(500., 320.));
    let p = screen(&s.view, &mid, rect);
    let mut nearest = f32::INFINITY;
    for sh in &frame.shapes {
        if let egui::Shape::LineSegment { points: [a, b], .. } = &sh.shape {
            let d = *b - *a;
            let t = ((p - *a).dot(d) / d.length_sq()).clamp(0., 1.);
            nearest = nearest.min(p.distance(*a + d * t));
        }
    }
    assert!(
        nearest < 4.,
        "visible midpoint {p:?} is {nearest} points from nearest drawn path segment"
    );
}

#[test]
fn escape_in_modal_preserves_current_captures() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.path_overlay.open = true;
    let at = handle(&draw(&ctx, &mut s, vec![]), "B");
    draw(
        &ctx,
        &mut s,
        vec![egui::Event::PointerMoved(at), button(at, true)],
    );
    draw(
        &ctx,
        &mut s,
        vec![egui::Event::PointerMoved(at + vec2(70., 30.))],
    );
    assert!(s.video_end.is_some());
    s.updates.open = true;
    draw(
        &ctx,
        &mut s,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }],
    );
    assert!(s.video_end.is_some());
    assert!(s.path_overlay.drag.is_none());
}

#[test]
fn escape_restores_implicit_captures_and_ends_the_drag() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.path_overlay.open = true;
    let at = handle(&draw(&ctx, &mut s, vec![]), "B");
    draw(
        &ctx,
        &mut s,
        vec![egui::Event::PointerMoved(at), button(at, true)],
    );
    let to = at + vec2(70., 30.);
    draw(&ctx, &mut s, vec![egui::Event::PointerMoved(to)]);
    assert!(s.video_end.is_some());
    draw(
        &ctx,
        &mut s,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }],
    );
    draw(&ctx, &mut s, vec![button(to, false)]);
    assert!(s.video_start.is_none() && s.video_end.is_none());
}
