#[cfg(test)]
mod p6audit_keys {
    use super::*;
    use crate::app::headless;
    use egui::{Event, FullOutput, Pos2};
    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            modifiers: Default::default(),
            pressed,
        }
    }
    fn text(frame: &FullOutput, label: &str) -> Pos2 {
        frame
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text == label => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {label}"))
    }
    fn draw(
        c: &egui::Context,
        e: &mut TimelineEditor,
        t: Timing,
        events: Vec<Event>,
    ) -> FullOutput {
        headless(
            c,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1250., 650.))),
                events,
                ..Default::default()
            },
            |ui| {
                e.show(
                    ui,
                    t,
                    &[Parameter {
                        name: "a".into(),
                        value: 0.75,
                        min: -1.,
                        max: 1.,
                    }],
                    &Default::default(),
                );
            },
        )
    }
    fn hold_playing(label: &str) -> (TimelineEditor, Timing) {
        let c = egui::Context::default();
        let opts = crate::video::VideoOptions {
            fps: 4,
            seconds: 1.,
            ..Default::default()
        };
        let t = opts.timing();
        let mut e = TimelineEditor::default();
        e.tracks.set_key("a", t.position(0), 0.1).unwrap();
        e.tracks.set_key("a", t.position(1), 0.2).unwrap();
        e.play_from_start(&opts);
        draw(&c, &mut e, t, vec![]);
        let p = text(&draw(&c, &mut e, t, vec![]), label);
        draw(&c, &mut e, t, vec![Event::PointerMoved(p), button(p, true)]);
        if e.playback.is_some() {
            e.playback = Some((Instant::now() - Duration::from_millis(300), 0));
            e.advance(&c, t);
            assert_eq!(e.position, t.position(1));
        }
        draw(&c, &mut e, t, vec![button(p, false)]);
        eprintln!(
            "{label} pressed on frame 1, then released 300ms later at 4fps: {:?}",
            e.tracks
        );
        (e, t)
    }
    #[test]
    fn formula_remove_must_delete_pressed_key() {
        let (e, t) = hold_playing("Delete a key");
        let keys = e.tracks.track("a").unwrap().keys();
        assert_eq!(keys.len(), 1);
        assert_eq!(
            keys[0].position,
            t.position(1),
            "Deleted neighbour instead of pressed formula key"
        );
    }
    #[test]
    fn formula_all_live_must_target_pressed_frame() {
        let (e, t) = hold_playing("Key all live values");
        assert_eq!(
            e.tracks
                .track("a")
                .unwrap()
                .key_at(t.position(1))
                .unwrap()
                .value,
            0.2
        );
        assert_eq!(
            e.tracks
                .track("a")
                .unwrap()
                .key_at(t.position(0))
                .unwrap()
                .value,
            0.75
        );
    }
    #[test]
    fn formula_diamond_drag_uses_release_position() {
        let run = |batch: u8| {
            let c = egui::Context::default();
            let t = Timing {
                fps: 31,
                seconds: 1.,
            };
            let mut e = TimelineEditor {
                open: true,
                ..Default::default()
            };
            e.tracks.set_key("a", t.position(5), 0.2).unwrap();
            draw(&c, &mut e, t, vec![]);
            let frame = draw(&c, &mut e, t, vec![]);
            let a = frame
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Path(p)
                        if p.points.len() == 4
                            && (p.points[2].y - p.points[0].y - 10.).abs() < 0.1 =>
                    {
                        Some(p.points[0] + vec2(0., 5.))
                    }
                    _ => None,
                })
                .expect("missing formula diamond");
            if batch == 2 {
                let b = a + vec2(310., 0.);
                draw(
                    &c,
                    &mut e,
                    t,
                    vec![
                        Event::PointerMoved(a),
                        button(a, true),
                        Event::PointerMoved(b),
                        button(b, false),
                    ],
                );
                return t.frame(e.tracks.track("a").unwrap().keys()[0].position);
            }
            draw(&c, &mut e, t, vec![Event::PointerMoved(a), button(a, true)]);
            draw(&c, &mut e, t, vec![Event::PointerMoved(a + vec2(90., 0.))]);
            let b = a + vec2(310., 0.);
            if batch == 1 {
                draw(
                    &c,
                    &mut e,
                    t,
                    vec![Event::PointerMoved(b), button(b, false)],
                );
            } else {
                draw(&c, &mut e, t, vec![Event::PointerMoved(b)]);
                draw(&c, &mut e, t, vec![button(b, false)]);
            }
            t.frame(e.tracks.track("a").unwrap().keys()[0].position)
        };
        let a = run(0);
        let b = run(1);
        assert_eq!(a, run(2));
        assert!(a >= 12, "positive control failed {a}");
        assert_eq!(a, b, "same drag, 0-based frames split={a} batched={b}");
    }
}
#[cfg(test)]
mod p6audit_keys_move {
    use super::*;
    use crate::app::{Studio, headless};

    fn panel(
        ctx: &egui::Context,
        s: &mut Studio,
        fx: bool,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        headless(
            ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(pos2(0., 0.), vec2(430., 2300.))),
                events,
                ..Default::default()
            },
            |ui| {
                if fx {
                    s.effects_controls(ui);
                } else {
                    s.camera_controls(ui);
                }
            },
        )
    }
    fn control(f: &egui::FullOutput, prefix: &str) -> egui::Pos2 {
        f.shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text.starts_with(prefix) => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()).center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {prefix}"))
    }
    fn pointer(p: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: p,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Default::default(),
        }
    }
    fn click(ctx: &egui::Context, s: &mut Studio, fx: bool, prefix: &str) {
        let p = control(&panel(ctx, s, fx, vec![]), prefix);
        panel(
            ctx,
            s,
            fx,
            vec![
                egui::Event::PointerMoved(p),
                pointer(p, true),
                pointer(p, false),
            ],
        );
    }
    #[test]
    fn camera_move_to_frame_should_follow_the_whole_drag() {
        let run = |split: u8, fx: bool| {
            let ctx = egui::Context::default();
            let mut s = Studio::with_context(&ctx);
            ctx.all_styles_mut(|st| st.animation_time = 0.);
            s.video_options.fps = 60;
            s.video_options.seconds = 10.;
            let t = s.video_timing();
            s.colours.camera.recorded = true;
            s.colours.camera.keys = vec![(Position::START, [1., 2., 1.])];
            s.timeline.seek_cinema(Position::START, t);
            s.colours.effects.enabled = true;
            s.colours.effects.recorded = true;
            s.colours.effects.keys = vec![(Position::START, s.colours.effects.base())];
            click(
                &ctx,
                &mut s,
                fx,
                if fx { "Effects" } else { "Camera · advanced" },
            );
            let frame = panel(&ctx, &mut s, fx, vec![]);
            let label = control(&frame, "Move to frame");
            let a = frame
                .shapes
                .iter()
                .find_map(|sh| match &sh.shape {
                    egui::Shape::Text(tex)
                        if tex.galley.job.text == "1"
                            && (tex.visual_bounding_rect().center().y - label.y).abs() < 8.
                            && tex.visual_bounding_rect().center().x > label.x =>
                    {
                        Some(tex.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .expect("frame number");
            panel(&ctx, &mut s, fx, vec![egui::Event::PointerMoved(a)]);

            let b = a + vec2(80., 0.);
            if split == 2 {
                panel(
                    &ctx,
                    &mut s,
                    fx,
                    vec![
                        pointer(a, true),
                        egui::Event::PointerMoved(b),
                        pointer(b, false),
                    ],
                );
            } else {
                panel(&ctx, &mut s, fx, vec![pointer(a, true)]);
                if split == 1 {
                    panel(
                        &ctx,
                        &mut s,
                        fx,
                        vec![egui::Event::PointerMoved(a + vec2(20., 0.))],
                    );
                }
                panel(&ctx, &mut s, fx, vec![egui::Event::PointerMoved(b)]);
                panel(&ctx, &mut s, fx, vec![pointer(b, false)]);
            }
            t.frame(if fx {
                s.colours.effects.keys[0].0
            } else {
                s.colours.camera.keys[0].0
            })
        };
        for fx in [false, true] {
            let single = run(0, fx);
            let split = run(1, fx);
            assert_eq!(single, run(2, fx));
            eprintln!(
                "Move to frame, 0-based after single 80pt step {single}, split at 20pt {split}"
            );
            assert!(single > 0);
            assert_eq!(single, split);
        }
    }
}
