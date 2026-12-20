#[cfg(test)]
mod p6audit_link {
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
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(350., 1400.),
                )),
                ..Default::default()
            },
            |ui| s.explore(ui),
        )
    }
    fn click(ctx: &egui::Context, s: &mut Studio, text: &str) {
        let p = draw(ctx, s, vec![])
            .shapes
            .iter()
            .find_map(|sh| match &sh.shape {
                egui::Shape::Text(t) if t.galley.job.text == text => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {text}"));
        for pressed in [true, false] {
            draw(
                ctx,
                s,
                vec![
                    egui::Event::PointerMoved(p),
                    egui::Event::PointerButton {
                        pos: p,
                        pressed,
                        button: egui::PointerButton::Primary,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
    }
    fn observe(s: &mut Studio, p: Project) {
        s.history.skip = false;
        s.history.observe(p, &s.project_snapshot(), false);
    }
    #[test]
    fn undo_unrelated_iteration_change_does_not_relink_a() {
        let ctx = egui::Context::default();
        let mut s = pair(&ctx);
        let p = s.history_snapshot();
        let iters = s.iterations;
        s.iterations += 10;
        observe(&mut s, p);
        let p = s.history_snapshot();
        click(&ctx, &mut s, "Neither");
        assert!(!s.follow_path);
        observe(&mut s, p);
        s.restore_edit(true);
        assert_eq!(s.iterations, iters);
        let a = s.video_start.clone();
        assert!(s.pan_by(0.15, 0.));
        assert!(
            s.video_start == a,
            "Undo of iterations silently restored {:?}, follow={} and moved A",
            s.linked_points,
            s.follow_path
        );
    }
    #[test]
    fn unrelated_undo_preserves_set_centre_here() {
        let ctx = egui::Context::default();
        let mut s = pair(&ctx);
        assert!(s.pan_by(0.15, 0.));
        let p = s.history_snapshot();
        s.iterations += 10;
        observe(&mut s, p);
        let p = s.history_snapshot();
        click(&ctx, &mut s, "Set centre here");
        assert_eq!(s.pan_offsets(), [0., 0.]);
        observe(&mut s, p);
        s.restore_edit(true);
        assert_eq!(
            s.pan_offsets(),
            [0., 0.],
            "Undo on iterations should preserve the new pan centre"
        );
    }
    #[test]
    fn paused_at_b_centre_pan_can_silently_rewrite_a() {
        let ctx = egui::Context::default();
        let mut s = pair(&ctx);
        assert!(s.pan_by(0.15, 0.));
        s.timeline.preview = true;
        s.timeline.position = crate::timeline::Position::END;
        let q = s.video_request(None);
        let pos = s.timeline.preview_position(q.timing());
        assert_eq!(pos, crate::timeline::Position::END);
        click(&ctx, &mut s, "Neither");
        assert!(s.follow_path, "link selector is unexpectedly enabled");
        click(&ctx, &mut s, "Centre pan");
        let next = s.video_request(None);
        assert_eq!(q.geometry_at(pos).0, next.geometry_at(pos).0);
        assert!(
            next.start == q.start,
            "A changed through Centre pan while the link controls were disabled, with no visible change at B"
        );
    }
    #[test]
    fn deep_pan_undo_redo_returns_exactly() {
        let ctx = egui::Context::default();
        for links in [[true, false], [false, true], [true, true]] {
            let mut s = pair(&ctx);
            s.view.zoom = 200.;
            s.colours.camera.axes[..3].copy_from_slice(&[-148., 65., 0.5]);
            s.linked_points = links;
            let before = s.history_snapshot();
            assert!(s.pan_by(0.15, -0.19));
            let after = s.history_snapshot();
            observe(&mut s, before.clone());
            s.restore_edit(true);
            assert!(s.history_snapshot() == before);
            s.restore_edit(false);
            assert!(s.history_snapshot() == after);
            s.set_pan_offsets(0., 0.);
            assert!(
                s.project_snapshot().camera_start == before.camera_start
                    && s.project_snapshot().camera_end == before.camera_end
            );
        }
    }
}
