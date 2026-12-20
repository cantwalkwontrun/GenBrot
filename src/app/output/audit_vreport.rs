#[cfg(test)]
mod p6audit_vreport {
    use super::*;
    fn review(ctx: &egui::Context, s: &mut Studio, fallback: bool) -> Vec<String> {
        s.backend = Backend::Gpu;
        s.video_follow_live = false;
        s.video_options.width = 7680;
        s.video_options.height = 4320;
        s.video_options.iterations = 10000;
        s.video_options.encoding_speed = 3;
        s.video_options.encoder = if fallback {
            Encoder::Nvidia
        } else {
            Encoder::Software
        };
        let request = s.video_request(None);
        let backend = crate::gpu::probe(
            &request.frame_request(crate::timeline::Position::START),
            &VideoControl::new().generation,
        );
        assert!(backend.starts_with("CPU"), "{backend}");
        let report = video::Preflight {
            destination: "clip.mp4".into(),
            frames: request.options.output_frames(),
            poses: 1,
            peak: (0., 0),
            available: Some(1 << 40),
            checkpoint_bytes: 0,
            cache: "Off".into(),
            repairable: false,
            encoder: Encoder::Software.name().into(),
            fallback: fallback.then(|| "No capable devices".into()),
            problem: None,
            processors: vec![format!("Source frame 1  ·  {backend}")],
        };
        s.checked = Some(Box::new(CheckedJob {
            job: VideoJob::Export,
            request,
            snapshot: None,
            report,
            accept_size: false,
        }));
        let mut draw = || {
            crate::app::headless(
                ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1450., 1100.),
                    )),
                    ..Default::default()
                },
                |_| s.show_check(ctx),
            )
        };
        draw();
        draw();
        draw()
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
                _ => None,
            })
            .collect()
    }
    #[test]
    fn software_fallback_displays_effective_memory_estimate() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        let texts = review(&ctx, &mut s, true);
        let observed = texts
            .iter()
            .find(|t| t.contains("Estimated buffers"))
            .unwrap();
        let approved = s.checked.take().unwrap().approved();
        assert_eq!(approved.request.options.encoder, Encoder::Software);
        let expected = video::memory_estimate(&approved.request.options);
        assert_eq!(
            observed, &expected,
            "Fallback shows estimate for rejected hardware encoder"
        );
    }
    #[test]
    fn cpu_only_fallback_cannot_claim_mixed_precision() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        let texts = review(&ctx, &mut s, false);
        let observed = texts.iter().find(|t| t.contains("Sampled frames")).unwrap();
        assert!(
            !observed.contains("Mixed"),
            "Actual {:?} but review says {observed}",
            s.checked.as_ref().unwrap().report.processors
        );
    }
}
