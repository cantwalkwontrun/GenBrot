#[cfg(test)]
mod p6audit_inspector {
    use super::*;

    fn sample() -> VideoRequest {
        let mut s = Studio::with_context(&egui::Context::default());
        s.backend = Backend::Cpu;
        s.video_options.width = 128;
        s.video_options.height = 96;
        s.video_options.fps = 1;
        s.video_options.set_forward_frames(4);
        s.video_options.blend_frames = 1;
        s.video_options.colour_speed = 0.;
        s.iterations = 32;
        s.video_request(None)
    }
    #[test]
    fn fixed_effect_preview_matches_blended_final_frame() {
        let mut q = sample();
        q.colours.effects.enabled = true;
        q.colours.effects.levels[5] = 1.;
        let study = Study::endpoints(q, &VideoControl::new()).unwrap();
        assert_eq!(study.difference, Some(0.));
        let playback = study.playback.as_ref().unwrap();
        let mut clock = Some(Instant::now() - Duration::from_millis(3100));
        let mut texture = None;
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            playback.show(ui, &mut clock, &mut texture)
        });
        let (index, tex) = texture.unwrap();
        assert_eq!(index, 3);
        let mut changed = None;
        for (id, t) in out.textures_delta.set.drain() {
            if id == tex.id() {
                let egui::ImageData::Color(im) = &t[0].image;
                changed = Some(
                    im.pixels()
                        .iter()
                        .zip(study.images[1].frame.rgba.as_chunks::<4>().0)
                        .filter(|(x, y)| x.to_array() != [y[0], y[1], y[2], y[3]])
                        .count(),
                );
            }
        }
        assert_eq!(
            changed,
            Some(0),
            "static camera, grain only, 100% loop blend: different final pixels {changed:?} of 12288"
        );
    }
    #[test]
    #[ignore = "requires working GPU"]
    fn full_blend_can_compare_first_frame_when_end_is_cpu_only() {
        let mut q = sample();
        q.end.zoom = 12.;
        let c = VideoControl::new();
        let first = Study::render(q.clone(), 0, true, &c).unwrap();
        let last = Study::render(q, 3, true, &c).unwrap();
        eprintln!(
            "GPU labels {}, {}; comparisons first {:?}, last {:?}",
            first.images[1].renderer, last.images[1].renderer, first.difference, last.difference
        );
        assert!(first.difference.is_some());
        for i in 0..2 {
            assert!(last.images[i].frame.rgba == first.images[i].frame.rgba);
        }
        assert_eq!(
            last.difference, first.difference,
            "identical image pair loses comparison on 100% first-frame blend"
        );
    }
}
#[cfg(test)]
mod p6audit_inspector_loupe {
    use super::*;
    #[test]
    fn loupe_must_not_cover_save_button_in_small_panel() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        s.backend = Backend::Cpu;
        s.iterations = 32;
        s.video_options.width = 512;
        s.video_options.height = 320;
        let control = Arc::new(VideoControl::new());
        let study = Study::render(s.video_request(None), 0, true, &control).unwrap();
        let (tx, rx) = mpsc::channel();
        assert!(tx.send(Ok(study)).is_ok());
        s.inspect.open = true;
        s.inspect.pending = Some((control, rx));
        s.inspect.show_loupe = true;
        s.inspect.zoom = 1.;
        s.inspect.centre = egui::pos2(0.75, 0.5);
        for h in [900., 720., 640., 600.] {
            let mut draw = || {
                headless(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(850., h),
                        )),
                        ..Default::default()
                    },
                    |_| s.show_inspector(&ctx),
                )
            };
            for _ in 0..3 {
                draw();
            }
            let out = draw();
            let Some(tex) = &s.inspect.loupes[0].texture else {
                continue;
            };
            let loupe = out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Mesh(m) if m.texture_id == tex.id() => Some(m.calc_bounds()),
                _ => None,
            });
            let save = out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text.contains("Save full PNG") => {
                    Some(t.visual_bounding_rect())
                }
                _ => None,
            });
            if let (Some(area), Some(button)) = (loupe, save) {
                eprintln!("window height {h} save {button:?} loupe {area:?}");
                assert!(
                    !area.contains(button.center()),
                    "Save full PNG centre covered by loupe at height {h}"
                );
            }
        }
    }
}
