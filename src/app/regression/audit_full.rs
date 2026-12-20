#[cfg(test)]
mod p6audit_full {
    use super::*;
    use egui::{Event, Pos2, pos2, vec2};
    fn draw(ctx: &egui::Context, s: &mut Studio, events: Vec<Event>) {
        headless(
            ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1450., 1120.))),
                events,
                ..Default::default()
            },
            |ui| s.draw(ui),
        );
    }
    fn btn(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Default::default(),
        }
    }
    fn key(key: egui::Key, modifiers: egui::Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }
    fn session(ctx: &egui::Context) -> Studio {
        let mut s = Studio::with_context(ctx);
        s.backend = Backend::Cpu;
        s.quality = 0.25;
        s.iterations = 32;
        s.appearance.left = true;
        s.appearance.fast_motion = true;
        s.appearance_saved = s.appearance;
        s.view.zoom = 120.;
        s.colours.camera.axes[..3].copy_from_slice(&[73., -63., 2.75]);
        s.video_start = Some(s.view.clone());
        s.video_end = Some(s.view.clone());
        s.follow_path = true;
        s.linked_points = [true, false];
        for _ in 0..3 {
            draw(ctx, &mut s, vec![]);
        }
        s
    }
    #[test]
    fn full_window_exact_escape_and_undo() {
        for escape in [false, true] {
            let ctx = egui::Context::default();
            let mut s = session(&ctx);
            let old = s.view.clone();
            let a = pos2(680., 460.);
            let b = a + vec2(82., 44.);
            draw(&ctx, &mut s, vec![Event::PointerMoved(a)]);
            draw(&ctx, &mut s, vec![btn(a, true)]);
            draw(&ctx, &mut s, vec![Event::PointerMoved(b)]);
            assert_ne!(s.view, old);
            assert_eq!(s.video_start.as_ref().unwrap().re, s.view.re);
            assert_eq!(s.video_end.as_ref(), Some(&old));
            eprintln!(
                "Window before cancel escape={escape}, pan {:?}",
                s.pan_offsets()
            );
            if escape {
                draw(
                    &ctx,
                    &mut s,
                    vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
                );
            }
            draw(&ctx, &mut s, vec![btn(b, false)]);
            if !escape {
                s.restore_edit(true);
            }
            assert_eq!(s.view, old);
            assert_eq!(s.video_start.as_ref(), Some(&old));
            assert_eq!(s.video_end.as_ref(), Some(&old));
            assert_eq!(s.pan_offsets(), [0., 0.]);
            assert!(s.follow_path && s.linked_points == [true, false]);
        }
    }
    #[test]
    fn full_window_drag_compressed() {
        let run = |batch| {
            let ctx = egui::Context::default();
            let mut s = session(&ctx);
            let a = pos2(680., 460.);
            let b = a + vec2(82., 44.);
            draw(&ctx, &mut s, vec![Event::PointerMoved(a)]);
            if batch {
                draw(
                    &ctx,
                    &mut s,
                    vec![btn(a, true), Event::PointerMoved(b), btn(b, false)],
                );
            } else {
                draw(&ctx, &mut s, vec![btn(a, true)]);
                draw(&ctx, &mut s, vec![Event::PointerMoved(b)]);
                draw(&ctx, &mut s, vec![btn(b, false)]);
            }
            s.pan_offsets()
        };
        let normal = run(false);
        let batched = run(true);
        assert_ne!(normal, [0., 0.]);
        assert_eq!(batched, normal);
    }
    #[test]
    fn matched_zoom_different_step_counts() {
        for x in [0., 0.25, 0.3125] {
            let mut a = View::default();
            let mut b = a.clone();
            let mut reference = a.clone();
            let start = reference.re.add(&Fixed::from_f64(x * reference.span()));
            for i in 1..=200 {
                let z = i as f64 / 10.;
                a.zoom_at(z, x, 0.);
                if i % 10 == 0 {
                    b.zoom_at(z, x, 0.);
                    reference.zoom = z;
                    reference.re = start.sub(&Fixed::from_f64(x * reference.span()));
                    let error = |v: &View| v.re.sub(&reference.re).to_f64() / v.span() * 300.;
                    if [100, 120, 130, 140, 150, 160, 200].contains(&i) {
                        eprintln!(
                            "Anchor {x} zoom exponent {z} errors (300pt canvas) steps of 0.1 and 1.0: {:.6}, {:.6}, pair gap {:.6}",
                            error(&a),
                            error(&b),
                            (error(&a) - error(&b)).abs()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn full_window_playback_completes_frames() {
        fn playing(fast: bool, fps: u32) -> usize {
            let ctx = egui::Context::default();
            let mut s = Studio::with_context(&ctx);
            s.backend = Backend::Cpu;
            s.quality = 0.25;
            s.iterations = 32;
            s.video_options.fps = fps;
            s.video_options.seconds = 10.;
            s.video_options.zoom_change = 2.;
            s.appearance.fast_motion = fast;
            s.appearance_saved = s.appearance;
            s.timeline.play_from_start(&s.video_options);
            let mut displayed = std::collections::BTreeSet::new();
            let mut rendered = std::collections::BTreeSet::new();
            let mut times = std::collections::BTreeSet::new();
            for _ in 0..20 {
                draw(&ctx, &mut s, vec![]);
                if let Some(f) = &s.displayed {
                    displayed.insert(f.generation);
                }
                if let Some(f) = &s.rendered {
                    rendered.insert(f.generation);
                }
                times.insert(s.timeline.position);
                std::thread::sleep(Duration::from_millis(15));
            }
            s.timeline.pause();
            for _ in 0..20 {
                draw(&ctx, &mut s, vec![]);
                if s.png_frame().is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            eprintln!(
                "Full window 20 draws, {fps}fps fast={fast}: {} playhead positions, {} rendered, {} displayed before pause. Settled frame ready={}",
                times.len(),
                rendered.len(),
                displayed.len(),
                s.png_frame().is_some()
            );
            assert!(s.png_frame().is_some() && rendered.len() >= 2);
            displayed.len()
        }
        let fast = playing(true, 120);
        assert!(fast > 0);
        for fps in [24, 60, 120] {
            assert!(playing(false, fps) > 0);
        }
    }
}
