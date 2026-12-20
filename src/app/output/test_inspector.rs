use super::*;

#[test]
fn centre_crop_save_label_matches_actual_png_dimensions() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.backend = Backend::Cpu;
    s.video_options.width = 512;
    s.video_options.height = 320;
    s.iterations = 32;
    let control = Arc::new(VideoControl::new());

    let study = Study::render_region(s.video_request(None), 0, true, true, &control).unwrap();
    let (tx, rx) = mpsc::channel();
    assert!(tx.send(Ok(study)).is_ok());
    s.inspect.open = true;
    s.inspect.zoom = 1.;
    s.inspect.centre = egui::pos2(0.5, 0.5);
    s.inspect.pending = Some((control, rx));
    let mut draw = || {
        crate::app::headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200., 800.),
                )),
                ..Default::default()
            },
            |_| s.show_inspector(&ctx),
        )
    };
    let _ = draw();
    let _ = draw();
    let result = draw();
    let labels: Vec<_> = result
        .shapes
        .iter()
        .filter_map(|item| match &item.shape {
            egui::Shape::Text(t) if t.galley.job.text.contains("PNG") => {
                Some(t.galley.job.text.as_str())
            }
            _ => None,
        })
        .collect();
    assert!(!labels.is_empty());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("frame.png");
    let frame = s.inspect.study.as_ref().unwrap().images[0].frame.clone();
    frame.save_png(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let dims = [16, 20].map(|o| u32::from_be_bytes(bytes[o..o + 4].try_into().unwrap()));
    eprintln!("output 512x320, button {labels:?}, saved PNG {dims:?}");
    assert!(
        dims == [512, 320]
            || labels
                .iter()
                .any(|name| name.to_lowercase().contains("crop")),
        "The full PNG action produces a {dims:?} crop for a 512x320 export: {labels:?}"
    );
}
#[test]
fn panoramic_inspector_can_show_native_pixels_at_max_detail() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.backend = Backend::Cpu;
    s.video_options.width = 7680;
    s.video_options.height = 64;
    s.iterations = 32;
    let control = Arc::new(VideoControl::new());
    let study = Study::render(s.video_request(None), 0, false, &control).unwrap();
    let (tx, rx) = mpsc::channel();
    assert!(tx.send(Ok(study)).is_ok());
    s.inspect.open = true;
    s.inspect.zoom = 64.;
    s.inspect.centre = egui::pos2(0.5, 0.5);
    s.inspect.show_loupe = true;
    s.inspect.pending = Some((control, rx));
    for _ in 0..4 {
        let _ = crate::app::headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200., 800.),
                )),
                ..Default::default()
            },
            |_| s.show_inspector(&ctx),
        );
    }
    let size = s.inspect.textures[0].resolution();
    let loupe = &s.inspect.loupes[0];
    eprintln!(
        "7680 x 64 at 64x detail, preview {size:?}, loupe {:?}",
        loupe.region
    );
    assert!(
        loupe.texture.is_some(),
        "1:1 loupe silently missing on valid 7680 x 64 frame, preview {size:?}, region {:?}",
        loupe.region
    );
}

#[test]
fn stretch_to_fit_uses_the_full_project_frame_rate() {
    let mut studio = Studio::with_context(&egui::Context::default());
    studio.video_options.fps = 120;
    studio.video_options.set_forward_frames(32);
    studio.colours.camera.animate = true;
    studio.colours.camera.axes[6] = 8.;
    let mut q = studio.video_request(None);
    q.plan_draft(true);
    assert!(q.draft_stretched());
    studio.stretch_to_draft(q.options.output_seconds());
    assert_eq!(studio.video_options.fps, 120);
    assert_eq!(studio.video_timing().frames(), 256);
    assert_eq!(
        studio.video_options.output_seconds(),
        q.options.output_seconds()
    );
}
