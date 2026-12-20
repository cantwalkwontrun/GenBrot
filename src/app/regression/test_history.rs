use super::*;

#[test]
fn formula_only_preset_roundtrips_loop_settings_when_include_move_enabled() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("test.json");
    s.preset_store = Some(path.clone());
    s.preset_name = "Looping Julia".into();
    s.include_move = true;
    s.formula.load(Some(JULIA.settings()));
    s.timeline
        .tracks
        .set_key("a", Position::START, 0.1)
        .unwrap();
    s.timeline.tracks.set_key("a", Position::END, -0.1).unwrap();
    s.video_options.seconds = 5.;
    s.video_options.fps = 30;
    s.video_options.ping_pong = true;
    s.video_options.repeat_count = 3;
    s.video_options.blend_frames = 7;
    let expected = s.video_options.output_frames();
    s.save_user_preset();
    let mut restored = Studio::with_context(&ctx);
    restored.user_presets = crate::presets::load(&path).unwrap();
    assert_eq!(restored.user_presets.len(), 1, "{:?}", s.preset_error);
    restored.apply_user_preset(0);
    assert_eq!(restored.timeline.tracks, s.timeline.tracks);
    let v = &restored.video_options;
    assert_eq!(
        (
            v.output_frames(),
            v.ping_pong,
            v.repeat_count,
            v.blend_frames
        ),
        (expected, true, 3, 7)
    );
}

#[test]
fn opening_recovery_as_copy_then_saving_leaves_original_unchanged() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    let d = tempfile::tempdir().unwrap();
    let source = d.path().join("source.mandelbrot");
    let dest = d.path().join("copy.mandelbrot");
    s.project_snapshot().write(&source).unwrap();
    let bytes = std::fs::read(&source).unwrap();
    s.open_project(source.clone(), true);
    assert!(s.project_files.path.is_none());
    s.iterations += 23;
    s.project_files
        .save(dest.clone(), &s.project_snapshot())
        .unwrap();
    assert_eq!(Project::read(&dest).unwrap().scene.iterations, s.iterations);
    assert_eq!(std::fs::read(&source).unwrap(), bytes);
}

#[test]
fn undo_notice_returns_the_removed_key() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    studio.colours.camera.recorded = true;
    studio.colours.camera.keys = vec![
        (Position::START, [1., 2., 1.]),
        (Position::END, [2., 3., 1.]),
    ];
    let before = studio.history_snapshot();
    studio.colours.camera.keys.remove(0);
    studio.history.skip = false;
    studio
        .history
        .observe(before, &studio.project_snapshot(), false);
    let mut draw = |events| {
        headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(850., 600.),
                )),
                events,
                ..Default::default()
            },
            |_| studio.key_undo_notice(&ctx),
        )
    };
    draw(vec![]);
    draw(vec![]);
    let notice = draw(vec![]);
    assert!(notice.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.job.text.contains("Removed Camera key"))));
    let pos = notice
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.job.text == "Undo" => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        })
        .unwrap();
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    draw(vec![egui::Event::PointerMoved(pos), button(true)]);
    draw(vec![button(false)]);
    assert_eq!(studio.colours.camera.keys.len(), 2);
    assert_eq!(studio.colours.camera.keys[0].0, Position::START);
}
