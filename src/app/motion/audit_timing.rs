#[cfg(test)]
mod p6audit_timing {
    use super::*;
    use crate::timeline::Position;
    #[test]
    fn stretch_button_should_change_duration_when_offered() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        s.video_options.fps = 24;
        s.video_options.ping_pong = true;
        s.video_options.set_forward_frames(4);
        s.video_options.zoom_change = 1.;
        let mut draft = s.video_request(None);
        draft.plan_draft(true);
        let src = s.video_options.output_seconds();
        let target = draft.options.output_seconds();
        assert!(draft.draft_stretched() && target > src);
        let draw = |s: &mut Studio, events| {
            headless(
                &ctx,
                egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(440., 540.),
                    )),
                    ..Default::default()
                },
                |ui| s.export_summary(ui, true),
            )
        };
        let find = |frame: &egui::FullOutput| {
            frame.shapes.iter().find_map(|sh| match &sh.shape {
                egui::Shape::Text(t) if t.galley.job.text == "Stretch timeline to fit draft" => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
        };
        let pos = find(&draw(&mut s, vec![])).unwrap();
        for pressed in [true, false] {
            draw(
                &mut s,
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
        let after = s.video_options.output_seconds();
        let again = find(&draw(&mut s, vec![])).is_some();
        assert!(
            after > src,
            "Source {src}s, target {target}s, after click {after}s, offered again={again}"
        );
    }
    #[test]
    fn returning_camera_keys_survive_shortening() {
        let mut s = Studio::with_context(&egui::Context::default());
        s.video_options.fps = 4;
        s.video_options.set_forward_frames(5);
        s.colours.camera.recorded = true;
        s.colours.camera.keys = vec![
            (Position::START, [0., 0., 1.]),
            (Position::from_fraction(0.5), [90., 0., 1.]),
            (Position::END, [0., 0., 1.]),
        ];
        assert!(s.video_request(None).distinct_poses() > 1);
        s.video_options
            .set_forward_frames(1u32.max(s.active_minimum()));
        s.fit_automation();
        let q = s.video_request(None);
        assert!(
            q.distinct_poses() > 1,
            "minimum {} frames collapses a 0/90/0 degree move to one static pose",
            q.timing().frames()
        );
    }
    #[test]
    fn draft_preserves_returning_key_move() {
        let mut s = Studio::with_context(&egui::Context::default());
        s.video_options.fps = 120;
        s.video_options.set_forward_frames(9);
        s.colours.camera.recorded = true;
        s.colours.camera.keys = vec![
            (Position::START, [0., 0., 1.]),
            (Position::from_fraction(0.25), [90., 0., 1.]),
            (Position::from_fraction(0.5), [0., 0., 1.]),
            (Position::END, [0., 0., 1.]),
        ];
        let mut q = s.video_request(None);
        let poses = q.distinct_poses();
        assert!(poses > 1);
        q.plan_draft(true);
        assert!(
            q.distinct_poses() > 1,
            "source had {poses} poses, draft has {} poses at {} frames",
            q.distinct_poses(),
            q.timing().frames()
        );
    }
    #[test]
    fn blended_seam_reports_visible_travel() {
        let s = Studio::with_context(&egui::Context::default());
        let mut q = s.video_request(None);
        q.options.set_forward_frames(5);
        q.options.repeat_count = 2;
        q.options.blend_frames = 1;
        q.options.smooth_camera = false;
        assert!(q.end.translate(q.start.span(), 0.));
        assert_eq!(q.options.blend_weight(4), 1.);
        let visible = (q
            .geometry_at(q.timing().position(3))
            .0
            .re
            .sub(&q.start.re)
            .to_f64()
            .abs()
            / q.start.span())
            * q.options.height as f64;
        let (peak, idx) = q.peak_step();
        let seam = q.centre_step(4);
        let last = q.centre_step(3);
        assert!(
            seam == 0. && (last - visible).abs() < 1e-6,
            "frame 4 to 5 should travel {visible}px, reports {last}px. Frames 5 and 6 both use first image but report {seam}px. Peak={peak}px at output frame {}",
            idx + 2
        );
    }
    #[test]
    fn full_turn_endpoint_is_the_start_orientation() {
        let mut s = Studio::with_context(&egui::Context::default());
        s.motion.kind = Move::Spin;
        s.motion.turns = 1;
        s.video_options.ping_pong = true;
        s.video_options.set_forward_frames(5);
        s.apply_move();
        let q = s.video_request(None);
        let a = q.geometry_at(Position::START).0;
        let b = q.geometry_at(Position::END).0;
        let delta = a
            .lens
            .0
            .iter()
            .zip(b.lens.0)
            .map(|(u, v)| (u - v).abs())
            .fold(0f64, f64::max);
        assert!(delta < 1e-12);
        assert_eq!(
            q.distinct_poses(),
            4,
            "0°, 90°, 180°, 270°, 360° counts both 0 and 360, lens diff {delta}"
        );
    }
}
