use super::*;
fn job(dir: &Path, stem: &str) -> VideoRequest {
    VideoRequest {
        options: VideoOptions {
            width: 64,
            height: 64,
            fps: 120,
            output: dir
                .join(format!("{stem}.mp4"))
                .to_string_lossy()
                .into_owned(),
            ..Default::default()
        },
        backend: Backend::Cpu,
        start: View::default(),
        end: View::default(),
        formula: None,
        colours: ColourSettings::default(),
        tracks: Tracks::default(),
    }
}

#[test]
fn draft_cannot_claim_full_resolution_output_after_truncation() {
    let dir = tempfile::tempdir().unwrap();
    let mut q = job(dir.path(), &format!("{}-draft", "x".repeat(238)));
    validate(&q).unwrap();
    let original = q.options.output.clone();
    q.make_draft().unwrap();
    assert_ne!(
        original, q.options.output,
        "draft claims full-size destination"
    );
}

#[test]
fn stretched_camera_draft_does_not_freeze_the_effects_for_most_of_the_clip() {
    let dir = tempfile::tempdir().unwrap();
    let mut q = job(dir.path(), "short");
    q.options.set_forward_frames(32);
    q.colours.camera.animate = true;
    q.colours.camera.axes[6] = 8.;
    q.colours.effects.enabled = true;
    q.colours.effects.levels[8] = 1.;
    q.make_draft().unwrap();
    let frames: Vec<_> = (0..q.timing().frames())
        .map(|i| q.frame_colours(q.timing().position(i)).effects.frame)
        .collect();
    assert!(
        frames.windows(2).all(|w| w[0] < w[1]),
        "source clock {frames:?}"
    );
}

#[test]
fn recovery_cannot_report_success_for_a_movie_without_a_track() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("broken.mp4");
    let dst = dir.path().join("copy.mp4");
    std::fs::write(
        &src,
        b"\0\0\0\x10ftypisom\0\0\0\0\0\0\0\x10moov\0\0\0\x08free\0\0\0\x09mdatX",
    )
    .unwrap();
    assert!(
        save_recovered(&src, &dst).is_err(),
        "reported a trackless 41-byte movie saved"
    );
}

#[test]
fn pose_count_omits_replaced_frame_and_repeated_passes() {
    let dir = tempfile::tempdir().unwrap();
    let mut q = job(dir.path(), "poses");
    q.options.set_forward_frames(8);
    q.options.repeat_count = 3;
    assert_eq!(q.distinct_poses(), 1);
    q.end.zoom = 2.;
    assert_eq!(q.distinct_poses(), 8);
    q.options.blend_frames = 3;
    assert_eq!(q.distinct_poses(), 7);
    let text = q.options.blend_summary().unwrap();
    assert!(text.contains("6–7") && text.contains("8 is replaced"));
    q.options.ping_pong = true;
    assert_eq!(q.distinct_poses(), 8);
    assert!(q.options.blend_summary().is_none());
}
