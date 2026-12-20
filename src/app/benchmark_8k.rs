use super::*;
use crate::timeline::Position;
fn tick(s: &mut Studio, ctx: &egui::Context) -> usize {
    let t = s.video_timing();
    let out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1440., 900.),
            )),
            max_texture_side: Some(8192),
            ..Default::default()
        },
        |ui| {
            s.receive();
            s.needs_render |= s.timeline.advance(ctx, t);
            s.update_texture(ctx);
            s.canvas(ui);
        },
    );
    out.textures_delta
        .set
        .iter()
        .flat_map(|(_, v)| v.iter())
        .filter(|v| v.image.resolution()[0] >= 1900 && v.image.resolution()[1] < 1000)
        .count()
}
fn run(s: &mut Studio, ctx: &egui::Context, label: &str, n: usize) {
    for k in 0..n {
        let t = Instant::now();
        let mut first = None;
        let mut tiles = 0;
        s.needs_render = true;
        loop {
            let m = tick(s, ctx);
            tiles += m;
            if m > 0 && first.is_none() {
                first = Some(t.elapsed().as_secs_f64());
            }
            if s.png_frame().is_some() && !s.colour_worker.busy && !s.needs_colour {
                break;
            }
            assert!(t.elapsed().as_secs() < 60, "{label} {}", s.status);
            std::thread::sleep(Duration::from_millis(2));
        }
        let ms = t.elapsed().as_secs_f64() * 1000.;
        let r = s.rendered.as_ref().unwrap();
        println!(
            "STILL {label} {k} {}x{} first_ms={:.1} full_ms={ms:.1} tiles={tiles} render_ms={:.1} {}",
            r.width,
            r.height,
            first.unwrap_or(0.) * 1000.,
            r.elapsed.as_secs_f64() * 1000.,
            r.renderer
        );
    }
}
fn play(s: &mut Studio, ctx: &egui::Context, label: &str, w: usize, fast: bool, secs: f64) {
    s.appearance.fast_motion = fast;
    s.preview_width = Some(w);
    s.video_options.fps = 30;
    s.video_options.seconds = secs;
    s.video_options.width = 7680;
    s.video_options.height = 4320;
    s.video_options.zoom_change = 0.65;
    s.colours.camera.animate = true;
    s.colours.camera.axes[3..].copy_from_slice(&[0., 0., 0., 1., 1.]);
    s.video_follow_live = true;
    let before = s.generation.load(Ordering::Relaxed);
    let start = Instant::now();
    s.timeline.play_from_start(&s.video_options);
    s.needs_render = true;
    let mut seen = std::collections::BTreeSet::new();
    let mut max_age = 0.;
    let mut widths = std::collections::BTreeSet::new();
    let mut intervals = Vec::new();
    let mut last = 0.;
    loop {
        let frame = Instant::now();
        tick(s, ctx);
        let elapsed = start.elapsed().as_secs_f64();
        if let Some(f) = s.displayed.as_ref()
            && f.generation > before
            && let Some(time) = f.time
            && elapsed < secs
            && seen.insert((time * 30.).round() as i32)
        {
            widths.insert(f.size[0]);
            intervals.push(elapsed - last);
            last = elapsed;
            max_age = f64::max(max_age, elapsed - time);
        }
        if !s.timeline.is_moving() && s.png_frame().is_some() && s.timeline.preview {
            break;
        }
        assert!(elapsed < secs + 50., "{}", s.status);
        std::thread::sleep(Duration::from_secs_f64(1. / 60.).saturating_sub(frame.elapsed()));
    }
    let actual = start.elapsed().as_secs_f64();
    let f = s.displayed.as_ref().unwrap();
    let first = intervals.first().copied().unwrap_or_default();
    intervals.sort_by(f64::total_cmp);
    println!(
        "PLAY {label} secs={secs} frames={} fps={:.2} worst_age_ms={:.0} first_ms={:.0} p95_ms={:.0} settle_ms={:.0} widths={widths:?} final={:?} time={:?}",
        seen.len(),
        seen.len() as f64 / secs,
        max_age * 1000.,
        first * 1000.,
        intervals
            .get(intervals.len() * 95 / 100)
            .copied()
            .unwrap_or_default()
            * 1000.,
        (actual - secs) * 1000.,
        f.size,
        f.time
    );
    assert_eq!(s.timeline.position, Position::END);
    assert_eq!(f.size, [w, w * 9 / 16]);
    assert!(!seen.is_empty());
    s.timeline.close();
    s.colours.camera.animate = false;
}
#[test]
#[ignore = "8K release benchmark, requires compute adapter and FFmpeg"]
fn preview_rates() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.samples = 1;
    s.iterations = 600;
    s.appearance.fast_motion = false;
    s.appearance.adaptive = false;
    s.backend = Backend::Gpu;
    s.preview_width = Some(1920);
    run(&mut s, &ctx, "warmup", 2);
    for backend in [Backend::Gpu, Backend::Cpu] {
        s.backend = backend;
        for width in [3840, 7680] {
            s.preview_width = Some(width);
            run(&mut s, &ctx, &format!("overview-{backend:?}-{width}"), 4);
        }
    }
    s.backend = Backend::Gpu;
    s.view.re = Fixed::parse("-0.743643887037151").unwrap();
    s.view.im = Fixed::parse("0.13182590420533").unwrap();
    s.view.zoom = 2.;
    run(&mut s, &ctx, "seahorse100x", 3);
    s.view = View::default();
    for (label, w, fast) in [
        ("8k-sharp", 7680, false),
        ("4k-sharp", 3840, false),
        ("1080-sharp", 1920, false),
        ("8k-fast", 7680, true),
    ] {
        play(&mut s, &ctx, label, w, fast, 6.);
    }
    s.appearance.adaptive = true;
    s.appearance.target_fps = 30;
    s.appearance.floor = 640;
    play(&mut s, &ctx, "8k-adaptive", 7680, true, 6.);
}

#[test]
#[ignore = "8K release benchmark, requires compute adapter and FFmpeg"]
fn export_thirty_frames() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.backend = Backend::Gpu;
    s.samples = 1;
    s.iterations = 600;
    s.preview_width = Some(7680);
    s.video_follow_live = true;
    s.video_options.fps = 30;
    s.video_options.seconds = 1.;
    s.video_options.width = 7680;
    s.video_options.height = 4320;
    s.video_options.zoom_change = 0.65;
    s.colours.camera.animate = true;
    s.colours.camera.axes[3..].copy_from_slice(&[0., 0., 0., 1., 1.]);
    let mut q = s.video_request(None);
    let dir = tempfile::tempdir_in(".").unwrap();
    let path = dir.path().join("30frames.mp4");
    q.options.output = std::path::absolute(&path)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let start = Instant::now();
    video::export(&q, None, Arc::new(VideoControl::new()), |_| {}).unwrap();
    let elapsed = start.elapsed().as_secs_f64();
    let result = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,nb_frames,r_frame_rate,codec_name",
            "-of",
            "json",
        ])
        .arg(&path)
        .output()
        .unwrap();
    let info: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    println!(
        "EXPORT30 elapsed={elapsed:.3}s fps={:.3} bytes={} {}",
        30. / elapsed,
        path.metadata().unwrap().len(),
        info
    );
    assert_eq!(info["streams"][0]["nb_frames"], "30");
    let decoded = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-xerror", "-i"])
        .arg(&path)
        .args(["-vf", "scale=320:180", "-f", "framemd5", "-"])
        .output()
        .unwrap();
    let n = std::str::from_utf8(&decoded.stdout)
        .unwrap()
        .lines()
        .filter(|s| !s.starts_with('#'))
        .map(|s| s.rsplit(',').next().unwrap())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    println!("distinct frames: {n}");
    assert!(decoded.status.success() && n == 30);
}
