#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod app;
mod cinema;
mod fixed;
mod formula;
mod fractal;
mod gpu;
mod presets;
mod project;
mod timeline;
#[cfg(windows)]
mod tray;
mod video;

use formula::JULIA;
use fractal::{Backend, ColourSettings, RenderRequest, View};
use std::sync::atomic::AtomicU64;

fn encode_png(output: impl std::io::Write, bytes: &[u8], w: u32, h: u32) -> std::io::Result<()> {
    use std::io::Write;
    let mut buffer = std::io::BufWriter::new(output);
    let mut encoder = png::Encoder::new(&mut buffer, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(bytes)?;
    writer.finish()?;
    buffer.flush()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .saturating_sub(1)
        .clamp(1, 24);
    let _ = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build_global();

    // A headless path makes the real rendering engine easy to verify without
    // taking over the user's desktop or opening a window.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|arg| arg == "--compare-renderers") {
        return compare_renderers();
    }
    if args.get(1).is_some_and(|arg| arg == "--render-sample") {
        let path = args.get(2).ok_or(
            "usage: --render-sample OUTPUT.png [deep|julia] [iterations] [width] [gpu] [16x9]",
        )?;
        let path = std::path::Path::new(path);
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("png"))
            || path.try_exists()?
        {
            return Err("Choose a new .png filename for the sample.".into());
        }
        if project::is_checkpoint(path) {
            return Err("Choose a path outside the video checkpoints.".into());
        }
        let deep = args.get(3).is_some_and(|arg| arg.starts_with("deep"));
        let julia = args.get(3).is_some_and(|arg| arg == "julia");
        let view = if deep {
            let number = args
                .get(3)
                .and_then(|arg| arg.strip_prefix("deep"))
                .and_then(|number| number.parse::<usize>().ok())
                .unwrap_or(1)
                .clamp(1, 9);
            match number {
                1 => app::deep_preset(),
                2 => app::deep_preset_two(),
                _ => app::upstream_preset(number - 1),
            }
        } else if julia {
            View {
                re: fixed::Fixed::zero(),
                ..View::default()
            }
        } else {
            View::default()
        };
        let iterations = args
            .get(4)
            .map(|arg| arg.parse::<u32>())
            .transpose()
            .map_err(|_| "Invalid iteration count")?
            .unwrap_or(if deep { 30_000 } else { 512 });
        let width = args
            .get(5)
            .map(|arg| arg.parse::<usize>())
            .transpose()
            .map_err(|_| "Invalid sample width")?
            .unwrap_or(if deep { 320 } else { 1100 });
        if !(1..=7680).contains(&width) || !(1..=500_000).contains(&iterations) {
            return Err("Sample width must be 1–7680 and iterations must be 1–500000.".into());
        }
        let height = if args.get(7).is_some_and(|arg| arg == "16x9") {
            (width * 9 / 16).max(1)
        } else if deep {
            (width * 3 / 4).max(1)
        } else {
            (width * 7 / 11).max(1)
        };
        let request = RenderRequest {
            camera_aspect: None,
            generation: 1,
            view,
            formula: if julia {
                let mut settings = JULIA.settings();
                let program = settings.compile()?;
                Some(settings.snapshot(&program))
            } else {
                None
            },
            width,
            height,
            max_iterations: iterations,
            samples: 1,
        };
        let backend = if args.get(6).is_some_and(|arg| arg == "gpu") {
            Backend::Gpu
        } else {
            Backend::Cpu
        };
        let image = fractal::render_on(backend, &request, &AtomicU64::new(1), false)
            .ok_or("render cancelled")?;
        let rgba = fractal::colourise(&image, &ColourSettings::default());
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(std::path::Path::new("."));
        let path = video::publication_path(path)?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(parent);
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        encode_png(
            file.as_file_mut(),
            &rgba,
            image.width as u32,
            image.height as u32,
        )?;
        file.as_file().sync_all()?;
        file.persist_noclobber(path)?;
        eprintln!(
            "Rendered {}x{} in {:.2?} · {}",
            image.width, image.height, image.elapsed, image.renderer
        );
        let escaped: Vec<_> = image
            .values
            .iter()
            .copied()
            .filter(|value| *value >= 0.0)
            .collect();
        eprintln!(
            "Escaped samples: {} / {}, range: {:?} to {:?}",
            escaped.len(),
            image.values.len(),
            escaped.iter().copied().reduce(f32::min),
            escaped.iter().copied().reduce(f32::max)
        );
        return Ok(());
    }

    // Exercise the actual FFmpeg pipe without opening a desktop window.
    if args
        .get(1)
        .is_some_and(|arg| arg == "--export-test" || arg == "--export-cancel-test")
    {
        let output = args
            .get(2)
            .ok_or("usage: --export-test OUTPUT.mp4 [zoom|nvidia|hevc|formula] [gpu] [checkpoints] [repeat] [ping-pong] [blend] [draft|estimate] [8k]")?;
        let mode = args.get(3).map(String::as_str).unwrap_or("colour");
        let flag = |name| args.iter().skip(4).any(|arg| arg == name);
        let draft = flag("draft");
        let mut tracks = timeline::Tracks::default();
        let (start, formula) = if mode == "formula" {
            let mut settings = JULIA.settings();
            let program = settings.compile()?;
            for (name, start, middle, end) in
                [("a", -0.123, -0.57, -0.42), ("b", 0.745, 0.46, 0.61)]
            {
                tracks.set_key(name, timeline::Position::START, start)?;
                tracks.set_key(name, timeline::Position::from_fraction(0.5), middle)?;
                tracks.set_key(name, timeline::Position::END, end)?;
                tracks.set_interpolation(name, timeline::Interpolation::Smooth);
            }
            (
                View {
                    re: fixed::Fixed::zero(),
                    ..View::default()
                },
                Some(settings.snapshot(&program)),
            )
        } else {
            (View::default(), None)
        };
        let options = video::VideoOptions {
            width: if flag("8k") {
                7680
            } else if draft {
                1920
            } else {
                320
            },
            height: if flag("8k") {
                4320
            } else if draft {
                1080
            } else {
                180
            },
            encoding_speed: if flag("8k") { 1 } else { 3 },
            fps: if draft { 30 } else { 8 },
            seconds: 1.0,
            iterations: 128,
            checkpoints: flag("checkpoints"),
            repeat_count: if flag("repeat") { 2 } else { 1 },
            ping_pong: flag("ping-pong"),
            blend_frames: if flag("blend") { 3 } else { 0 },
            colour_speed: if mode == "formula" { 0.0 } else { 0.04 },
            output: output.clone(),
            samples: if mode == "ssaa" { 8 } else { 1 },
            encoder: if mode == "hevc" {
                video::Encoder::Hevc
            } else if mode == "nvidia" {
                video::Encoder::Nvidia
            } else {
                video::Encoder::Software
            },
            ..Default::default()
        };
        let mut end = start.clone();
        if matches!(mode, "zoom" | "hevc" | "nvidia") {
            end.zoom += 0.7;
            end.translate(0.15, 0.05);
        }
        let mut request = video::VideoRequest {
            backend: if flag("gpu") {
                Backend::Gpu
            } else {
                Backend::Cpu
            },
            options,
            start,
            end,
            colours: ColourSettings::default(),
            formula,
            tracks,
        };
        if draft {
            request.make_draft()?;
        }
        let control = std::sync::Arc::new(video::VideoControl::new());
        if flag("preflight") {
            let check = video::Preflight::check(&request, &control)?;
            if let Some(reason) = check.fallback {
                eprintln!("Using software H.264 fallback. {reason}");
                request.options.use_software_fallback();
            }
            if let Some(msg) = check.problem {
                return Err(msg.into());
            }
        }
        if flag("estimate") {
            eprintln!("{}", video::estimate(&request, &control)?);
            return Ok(());
        }
        let cancel = args[1] == "--export-cancel-test";
        let cancel_control = std::sync::Arc::clone(&control);
        let mut issued = false;
        let result = video::export(&request, None, control, |progress| {
            eprintln!(
                "Frame {}/{} · {} · {} frames reused",
                progress.completed, progress.total, progress.renderer, progress.reused
            );
            if cancel && progress.completed >= 1 {
                issued = true;
                cancel_control.cancel();
            }
        });
        if cancel {
            if !issued
                || !cancel_control.is_cancelled()
                || !matches!(result.as_deref(),Err(e) if e=="Export cancelled.")
            {
                result?;
                return Err("No cancellation was observed".into());
            }
            if !std::path::Path::new(&request.options.output).try_exists()? {
                eprintln!("Cancellation stopped the export without creating the output.");
                return Ok(());
            }
            return Err("Cancellation did not complete safely".into());
        }
        eprintln!("Saved {}", result?.display());
        return Ok(());
    }

    let tray_check = args.get(1).is_some_and(|arg| arg == "--tray-smoke-test");
    let smoke = tray_check || args.get(1).is_some_and(|arg| arg == "--smoke-test");
    let smoke_ms = args
        .get(2)
        .and_then(|arg| arg.parse::<u64>().ok())
        .unwrap_or(500)
        .clamp(500, 15_000);
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([850.0, 600.0])
            .with_icon(app::brand_icon_data())
            .with_visible(!smoke),
        ..Default::default()
    };
    eframe::run_native(
        concat!("GenBrot ", env!("CARGO_PKG_VERSION")),
        options,
        Box::new(move |cc| {
            if smoke {
                let context = cc.egui_ctx.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(smoke_ms));
                    context.send_viewport_cmd(eframe::egui::ViewportCommand::Close);
                    context.request_repaint();
                });
            }
            Ok(Box::new(app::Studio::new(cc, !smoke || tray_check)))
        }),
    )?;
    Ok(())
}

fn compare_renderers() -> Result<(), Box<dyn std::error::Error>> {
    let active = AtomicU64::new(1);
    let examples = std::iter::once(("Mandelbrot", None)).chain(
        formula::EXAMPLES
            .into_iter()
            .map(|example| (example.name, Some(example))),
    );
    for (name, example) in examples {
        let formula = example
            .map(|example| {
                let mut settings = example.settings();
                let program = settings.compile()?;
                Ok::<_, String>(settings.snapshot(&program))
            })
            .transpose()?;
        let (width, height, max_iterations) = if name == "Mandelbrot" || name == "Julia" {
            (1280, 720, 600)
        } else {
            (320, 180, 192)
        };
        let request = RenderRequest {
            camera_aspect: None,
            generation: 1,
            view: View::default(),
            formula,
            width,
            height,
            max_iterations,
            samples: 1,
        };
        let cpu =
            fractal::render_on(Backend::Cpu, &request, &active, false).ok_or("CPU cancelled")?;
        let warmup =
            fractal::render_on(Backend::Gpu, &request, &active, false).ok_or("GPU cancelled")?;
        if !warmup.renderer.starts_with("GPU") {
            return Err(warmup.renderer.into());
        }
        let gpu =
            fractal::render_on(Backend::Gpu, &request, &active, false).ok_or("GPU cancelled")?;
        if !gpu.renderer.starts_with("GPU") {
            return Err(gpu.renderer.into());
        }
        let mismatches = cpu
            .values
            .iter()
            .zip(&gpu.values)
            .filter(|(a, b)| (**a < 0.0) != (**b < 0.0))
            .count();
        let percent = 100.0 * mismatches as f64 / cpu.values.len() as f64;
        eprintln!(
            "{name}: CPU {:?}, {} {:?}, {percent:.3}% escape classification difference",
            cpu.elapsed, gpu.renderer, gpu.elapsed
        );
        if percent > 0.5 {
            return Err(
                "CPU and GPU produced substantially different escape classifications.".into(),
            );
        }
    }
    Ok(())
}

#[test]
fn quick_png_reports_buffered_write_failure() {
    struct Full;
    impl std::io::Write for Full {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("disk full"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    assert!(encode_png(Full, &[0; 64 * 64 * 4], 64, 64).is_err());
}
