use super::*;

fn colour_in_flight(ctx: &egui::Context, moving: bool) -> Studio {
    let mut s = Studio::with_context(ctx);
    s.backend = Backend::Cpu;
    s.appearance.fast_motion = true;
    s.appearance.adaptive = true;
    s.appearance.floor = 128;
    if moving {
        s.pan_drag = Some(PanDrag {
            horizontal: true,
            range: 1.,
            other: 0.,
            latch: None,
        });
        s.set_pan_offsets(0.1, 0.);
    }
    s.schedule(48, 32);
    let end = Instant::now() + Duration::from_secs(5);
    while s.rendering {
        s.receive();
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(1));
    }
    s.update_texture(ctx);
    assert!(s.colour_worker.busy);
    s
}

fn poll_colour(ctx: &egui::Context, s: &mut Studio) {
    let end = Instant::now() + Duration::from_secs(5);
    while s.colour_worker.busy {
        s.update_texture(ctx);
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn released_pan_before_canvas_scheduling() {
    let ctx = egui::Context::default();
    let mut s = colour_in_flight(&ctx, true);
    s.set_pan_offsets(0.3, 0.);
    s.pan_drag = None;
    assert!(s.needs_render && !s.preview_moving());
    // As in draw(), poll after sidebar changes and before artwork()/canvas().
    poll_colour(&ctx, &mut s);
    assert!(
        s.displayed.is_none(),
        "just published obsolete moving camera at 0.1 after release at 0.3"
    );
}

#[test]
fn stationary_work_must_not_train_moving_edge() {
    let ctx = egui::Context::default();
    let mut s = colour_in_flight(&ctx, false);
    s.performance.adaptive_edge = 960;
    s.pan_drag = Some(PanDrag {
        horizontal: true,
        range: 1.,
        other: 0.,
        latch: None,
    });
    s.set_pan_offsets(0.2, 0.);
    s.schedule(48, 32);
    poll_colour(&ctx, &mut s);
    assert_eq!(
        s.performance.adaptive_edge, 960,
        "stationary colour completion changed adaptive playback before any moving frame was received"
    );
}

#[test]
fn sharp_zoom_out_should_keep_existing_scale() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.backend = Backend::Cpu;
    s.view.zoom = 1.;
    s.appearance.fast_motion = false;
    s.appearance.smoothing_ms = 0;
    s.schedule(48, 32);
    wait_for_image(&mut s, &ctx);
    let id = s.texture.as_ref().unwrap().id();
    s.zoom_from_centre(-0.1);
    let frame = headless(&ctx, egui::RawInput::default(), |ui| {
        let (r, resp) =
            ui.allocate_exact_size(egui::vec2(480., 320.), egui::Sense::click_and_drag());
        s.navigate_canvas(&resp, r);
        s.paint_canvas(ui, r);
    });
    assert!((s.view.zoom - 0.9).abs() < 1e-9);
    let w = frame
        .shapes
        .iter()
        .find_map(|it| match &it.shape {
            egui::Shape::Mesh(mesh) if mesh.texture_id == id => Some(mesh.calc_bounds().width()),
            _ => None,
        })
        .expect("previous texture drawn");
    assert!(
        (w - 480.).abs() < 0.01,
        "Sharp changed image width from 480 to {w}"
    );
}
