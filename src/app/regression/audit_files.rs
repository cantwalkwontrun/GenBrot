#[cfg(test)]
mod p6audit_files {
    use super::*;
    #[test]
    fn displayed_preset_timing_is_restored_for_palette_only_animation() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        let path = dir.path().join("presets.json");
        s.preset_store = Some(path.clone());
        s.include_move = true;
        s.preset_name = "Single pass".into();
        s.video_options.seconds = 5.;
        s.video_options.fps = 24;
        s.video_options.colour_speed = 0.2;
        s.video_options.ping_pong = false;
        s.video_options.repeat_count = 1;
        let frame = headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(560., 950.),
                )),
                ..Default::default()
            },
            |ui| s.preset_controls(ui),
        );
        assert!(frame.shapes.iter().any(|sh|matches!(&sh.shape,egui::Shape::Text(t) if t.galley.job.text.contains("120 frames · 5.000 s total"))));
        s.save_user_preset();
        assert_eq!(s.user_presets.len(), 1, "{:?}", s.preset_error);
        let mut restored = Studio::with_context(&ctx);
        restored.user_presets = crate::presets::load(&path).unwrap();
        restored.video_options.repeat_count = 5;
        restored.video_options.ping_pong = true;
        restored.apply_user_preset(0);
        let o = &restored.video_options;
        assert_eq!(o.colour_speed, 0.2);
        eprintln!(
            "Displayed single play 5.000s/120 frames, reloaded {} plays {}s {} frames",
            o.repeat_count,
            o.output_seconds(),
            o.output_frames()
        );
        assert_eq!(
            (o.repeat_count, o.ping_pong, o.output_frames()),
            (1, false, 120)
        );
    }
    #[test]
    fn failed_preset_save_does_not_commit_pending_coordinate() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Studio::with_context(&egui::Context::default());
        s.preset_store = Some(dir.path().join("library.json"));
        s.preset_name = "Failed save".into();
        std::fs::write(s.preset_store.as_ref().unwrap(), b"broken").unwrap();
        assert!(s.pan_by(0.15, 0.));
        let original = s.view.clone();
        let offsets = s.pan_offsets();
        s.coordinate_re = "0.375".into();
        s.coordinate_dirty = true;
        s.save_user_preset();
        assert!(s.preset_error.is_some());
        eprintln!(
            "Before failed preset save centre {} pan {:?}, after {} pan {:?}, draft dirty {}",
            original.re.to_f64(),
            offsets,
            s.view.re.to_f64(),
            s.pan_offsets(),
            s.coordinate_dirty
        );
        assert!(s.coordinate_dirty && s.view == original && s.pan_offsets() == offsets);
    }
    #[test]
    fn preset_name_limit_is_characters() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Studio::with_context(&egui::Context::default());
        s.preset_store = Some(dir.path().join("library.json"));
        s.preset_name = "海".repeat(28);
        assert_eq!(s.preset_name.chars().count(), 28);
        s.save_user_preset();
        assert_eq!(
            s.user_presets.len(),
            1,
            "28 characters rejected: {:?}",
            s.preset_error
        );
    }
}
