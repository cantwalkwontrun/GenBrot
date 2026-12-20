use super::*;
fn pair(ctx: &egui::Context) -> Studio {
    let mut s = Studio::with_context(ctx);
    s.video_start = Some(s.view.clone());
    s.video_end = Some(View {
        zoom: 5.,
        ..s.view.clone()
    });
    s.follow_path = true;
    s.linked_points = [true, false];
    s
}
fn draw(ctx: &egui::Context, s: &mut Studio, events: Vec<egui::Event>) -> egui::FullOutput {
    headless(
        ctx,
        egui::RawInput {
            events,
            ..Default::default()
        },
        |ui| s.path_link_controls(ui),
    )
}
fn click(ctx: &egui::Context, s: &mut Studio, label: &str) {
    let frame = draw(ctx, s, vec![]);
    let pos = frame
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(t) if t.galley.job.text == label => {
                Some(t.galley.rect.translate(t.pos.to_vec2()).center())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing {label}"));
    for pressed in [true, false] {
        draw(
            ctx,
            s,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: Default::default(),
                },
            ],
        );
    }
}
#[test]
fn switching_a_b_and_both_moves_only_selected_points() {
    let ctx = egui::Context::default();
    let mut s = pair(&ctx);
    for (label, points) in [
        ("B", [false, true]),
        ("Both", [true, true]),
        ("A", [true, false]),
    ] {
        click(&ctx, &mut s, label);
        assert_eq!(s.linked_points, points);
        let before = s.video_request(None);
        assert!(s.pan_by(0.125, 0.));
        let after = s.video_request(None);
        assert_eq!(
            [
                before.start.re != after.start.re,
                before.end.re != after.end.re
            ],
            points
        );
        assert_eq!(after.end.zoom, 5.);
    }
}
#[test]
fn clearing_selected_start_in_video_export_should_not_depend_on_explore_visibility() {
    let ctx = egui::Context::default();
    let mut hidden = pair(&ctx);
    let mut shown = pair(&ctx);
    // Video export Clear start (app.rs:2019-2026). Next frame, only
    // the Explore tab draws path_link_controls.
    hidden.video_start.take();
    shown.video_start.take();
    draw(&ctx, &mut shown, vec![]);
    assert!(hidden.pan_by(0.125, 0.) && shown.pan_by(0.125, 0.));
    assert_eq!(
        hidden.video_end.as_ref().unwrap().re,
        shown.video_end.as_ref().unwrap().re,
        "Drawing Explore alone changes whether the remaining B moves"
    );
}
#[test]
fn undo_release_a_should_keep_b_pinned() {
    let ctx = egui::Context::default();
    let mut s = pair(&ctx);
    let prior = s.history_snapshot();
    click(&ctx, &mut s, "A · linked");
    assert!(s.video_start.is_none());
    s.history.skip = false;
    s.history.observe(prior, &s.project_snapshot(), false);
    s.restore_edit(true);
    assert!(s.video_start.is_some());
    let end = s.video_end.as_ref().unwrap().re.clone();
    assert!(s.pan_by(0.125, 0.));
    assert_eq!(s.video_start.as_ref().unwrap().re, s.view.re);
    assert_eq!(
        s.video_end.as_ref().unwrap().re,
        end,
        "Undo widened A-only to Both"
    );
}
#[test]
fn undo_apply_and_play_should_restore_linked_pans() {
    let ctx = egui::Context::default();
    let mut s = pair(&ctx);
    let prior = s.history_snapshot();
    s.apply_move();
    assert!(s.video_start.is_none());
    s.history.skip = false;
    s.history.observe(prior, &s.project_snapshot(), false);
    s.restore_edit(true);
    assert!(s.pan_by(0.125, 0.));
    assert_eq!(
        s.video_start.as_ref().unwrap().re,
        s.view.re,
        "Undo lost A link"
    );
}
