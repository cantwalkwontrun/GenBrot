use super::*;

pub struct Preflight {
    pub destination: PathBuf,
    pub frames: u32,
    pub available: Option<u64>,
    pub checkpoint_bytes: u64,
    pub cache: String,
    pub encoder: String,
    pub problem: Option<String>,
    pub processors: Vec<String>,
}

impl Preflight {
    pub fn check(request: &VideoRequest, control: &VideoControl) -> Result<Self, String> {
        validate_render(request)?;
        let opts = &request.options;
        validate_output_name(&opts.output)?;
        if opts.ffmpeg.trim().is_empty() {
            return Err("Choose an FFmpeg executable.".into());
        }
        let destination = std::path::absolute(opts.output.trim()).map_err(|e| e.to_string())?;
        let mut problem = destination
            .exists()
            .then(|| "Output already exists. Choose a fresh filename.".to_owned());
        let parent = destination.parent().ok_or("Missing destination folder.")?;
        let folder = parent
            .ancestors()
            .find(|p| p.exists())
            .ok_or("Destination drive unavailable.")?;
        if !folder.is_dir() {
            return Err("Destination is not a folder.".into());
        }
        let available = free_space(folder);
        let timing = request.timing();
        let frames = opts.output_frames();
        let mut processors = Vec::new();
        let mut previous = None;
        for index in [0, timing.last_frame() / 2, timing.last_frame()] {
            if previous == Some(index) {
                continue;
            }
            previous = Some(index);
            let frame = request.frame_request(timing.position(index));
            frame.check_precision()?;
            let backend = match request.backend {
                Backend::Gpu => crate::gpu::probe(&frame, &control.generation),
                Backend::Cpu => "CPU".to_string(),
            };
            processors.push(format!("Source frame {}  ·  {backend}", index + 1));
        }
        let mut checkpoint_bytes = 0;
        let cache = if opts.checkpoints {
            checkpoint_bytes =
                u64::from(opts.width) * u64::from(opts.height) * 4 * u64::from(timing.frames());
            match checkpoint::Checkpoints::inspect(request) {
                Ok(true) => "Compatible • verify each saved frame before reuse".into(),
                Ok(false) => "New checkpoint folder".into(),
                Err(error) => {
                    problem = Some(error);
                    "Incompatible • existing files preserved".into()
                }
            }
        } else {
            "Off".into()
        };
        if available == Some(0) {
            return Err("No free space on the output drive.".into());
        }
        if control.is_cancelled() {
            return Err("Check cancelled.".into());
        }
        check_encoder(opts, folder, control)?;
        Ok(Self {
            destination,
            frames,
            available,
            checkpoint_bytes,
            cache,
            encoder: opts.encoder.name().into(),
            problem,
            processors,
        })
    }
}

// Exercise the actual encoder and hardware at the requested frame size. Listing
// encoders alone cannot detect a missing NVENC driver or unsupported dimensions.
fn check_encoder(
    options: &VideoOptions,
    folder: &Path,
    control: &VideoControl,
) -> Result<(), String> {
    let probe = tempfile::Builder::new()
        .prefix(".genbrot-encoder-check-")
        .suffix(".mp4")
        .tempfile_in(folder)
        .map_err(|e| format!("Cannot write to the output drive. {e}"))?
        .into_temp_path();
    let mut log = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut command = Command::new(options.ffmpeg.trim());
    command
        .args([
            "-hide_banner",
            "-nostdin",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg(format!(
            "color=size={}x{}:rate={}",
            options.width, options.height, options.fps
        ))
        .args(["-frames:v", "1", "-an"]);
    configure_encoder(&mut command, options);
    let mut child = command
        .args(["-pix_fmt", "yuv420p", "-movflags", "+faststart", "-y"])
        .arg(&probe)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log.try_clone().map_err(|e| e.to_string())?)
        .spawn()
        .map_err(|e| format!("Could not start FFmpeg. {e}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return check_mp4_header(&probe),
            Ok(Some(_)) => {
                use std::io::Seek;
                let _ = log.rewind();
                let mut message = String::new();
                let _ = log.take(4096).read_to_string(&mut message);
                return Err(format!(
                    "{} encoder test failed. {}",
                    options.encoder.name(),
                    message.trim()
                ));
            }
            Ok(None) if !control.is_cancelled() && start.elapsed() < Duration::from_secs(15) => {
                std::thread::sleep(Duration::from_millis(40));
            }
            other => {
                let _ = child.kill();
                let _ = child.wait();
                super::discard_temporary(probe)?;
                return Err(if control.is_cancelled() {
                    "Check cancelled.".into()
                } else if let Err(e) = other {
                    e.to_string()
                } else {
                    "Encoder check timed out.".into()
                });
            }
        }
    }
}

#[cfg(windows)]
fn free_space(directory: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            path: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let path: Vec<u16> = directory.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0;
    // SAFETY: path is NUL terminated and alive for this call. The two optional
    // outputs are null and the available-byte pointer refers to a writable u64.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(available)
}

#[cfg(not(windows))]
fn free_space(directory: &Path) -> Option<u64> {
    let result = Command::new("df").arg("-Pk").arg(directory).output().ok()?;
    let text = std::str::from_utf8(&result.stdout).ok()?;
    text.lines()
        .last()?
        .split_whitespace()
        .nth(3)?
        .parse::<u64>()
        .ok()?
        .checked_mul(1024)
}
