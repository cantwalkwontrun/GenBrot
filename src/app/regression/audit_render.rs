#[cfg(test)]
mod p6audit_render {
    use super::*;

    fn complete_workers(s: &mut Studio, ctx: &egui::Context) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            s.receive();
            s.update_texture(ctx);
            if !s.rendering && !s.colour_worker.busy && !s.needs_colour {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    fn canvas(s: &mut Studio, ctx: &egui::Context) {
        headless(
            ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(192., 108.),
                )),
                ..Default::default()
            },
            |ui| s.canvas(ui),
        );
    }
    fn motion(fast: bool, timeline: bool) -> usize {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        s.backend = Backend::Cpu;
        s.appearance.fast_motion = fast;
        s.appearance.adaptive = true;
        s.quality = 0.5;
        s.iterations = 40;
        s.video_options.zoom_change = 1.;
        if timeline {
            s.timeline.play_from_start(&s.video_options);
        } else {
            s.pan_drag = Some(PanDrag {
                horizontal: true,
                range: 1.,
                other: 0.,
                latch: None,
            });
        }
        canvas(&mut s, &ctx);
        let mut visible = std::collections::BTreeSet::new();
        // While the previous job is in flight, advance the playhead or drag
        // in the sidebar. draw() polls colour after the edit, before canvas().
        for i in 1..=6 {
            if timeline {
                s.timeline.position = s.video_timing().position(i);
                s.needs_render = true;
            } else {
                s.set_pan_offsets(i as f64 / 40., 0.);
            }
            assert!(s.needs_render && s.preview_moving());
            complete_workers(&mut s, &ctx);
            if let Some(f) = &s.displayed {
                visible.insert(f.generation);
            }
            canvas(&mut s, &ctx);
        }
        let last = s.generation.load(Ordering::Relaxed);
        s.timeline.pause();
        s.pan_drag = None;
        canvas(&mut s, &ctx);
        complete_workers(&mut s, &ctx);
        assert!(s.png_frame().is_some());
        eprintln!(
            "fast {fast}, timeline {timeline}: generations through {last}, shown in motion {visible:?}, settled {}",
            s.png_frame().unwrap().generation
        );
        visible.len()
    }
    #[test]
    fn sharp_pan_advances_during_continuous_motion() {
        assert_eq!(motion(true, false), 6);
        assert!(
            motion(false, false) > 0,
            "Sharp dropped all six completed camera jobs while the slider moved"
        );
    }
    #[test]
    fn sharp_playback_advances_when_each_frame_is_late() {
        assert_eq!(motion(true, true), 6);
        assert!(
            motion(false, true) > 0,
            "Sharp dropped all six completed timeline frames while the playhead advanced"
        );
    }
    #[test]
    fn sharp_large_pan_retains_some_image() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        s.backend = Backend::Cpu;
        s.appearance.fast_motion = false;
        s.schedule(48, 32);
        wait_for_image(&mut s, &ctx);
        let id = s.texture.as_ref().unwrap().id();
        let mut rect = egui::Rect::NOTHING;
        let mut paint = |s: &mut Studio, events| {
            headless(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000., 600.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let (r, response) = ui
                        .allocate_exact_size(egui::vec2(480., 320.), egui::Sense::click_and_drag());
                    rect = r;
                    s.navigate_canvas(&response, r);
                    s.paint_canvas(ui, r);
                },
            )
        };
        let p = egui::pos2(150., 150.);
        paint(&mut s, vec![egui::Event::PointerMoved(p)]);
        paint(
            &mut s,
            vec![egui::Event::PointerButton {
                pos: p,
                pressed: true,
                button: egui::PointerButton::Primary,
                modifiers: Default::default(),
            }],
        );
        let frame = paint(
            &mut s,
            vec![egui::Event::PointerMoved(p + egui::vec2(520., 10.))],
        );
        assert!(s.pan_offsets()[0] < -1.5);
        let tex = frame
            .shapes
            .iter()
            .find_map(|it| match &it.shape {
                egui::Shape::Mesh(m) if m.texture_id == id => Some(m.calc_bounds()),
                _ => None,
            })
            .unwrap();
        assert!(
            rect.intersects(tex),
            "no texture visible after large pan: canvas {rect:?}, projected {tex:?}"
        );
    }
}
