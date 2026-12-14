//! Cancellable MP4 export. The fractal renderer produces RGBA frames and
//! FFmpeg encodes them; no shell is involved and existing output is protected.

mod checkpoint;
mod publication;
pub use publication::save_recovered;
mod loops;
pub use loops::blend;
mod preflight;
pub use preflight::Preflight;

use crate::formula::{Formula, MAX_FORMULA_ZOOM};
use crate::fractal::{self, Backend, ColourSettings, RenderRequest, Rendered, View};
use crate::timeline::{Interpolation, MAX_REPEATS, Position, Repeats, Timing, Tracks};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

const CACHE_BYTES: usize = 128 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Encoder {
    Software,
    Nvidia,
}

impl Encoder {
    pub fn name(self) -> &'static str {
        match self {
            Self::Software => "H.264 · CPU",
            Self::Nvidia => "H.264 · NVIDIA",
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoOptions {
    // Set only on a transient draft request. The encoder sees width × height.
    #[serde(skip)]
    pub(crate) draft_content: Option<[u32; 2]>,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub seconds: f64,
    #[serde(default = "one_pass")]
    pub repeat_count: u32,
    #[serde(default)]
    pub ping_pong: bool,
    #[serde(default)]
    pub blend_frames: u32,
    pub iterations: u32,
    pub samples: usize,
    pub quality: u32,
    pub encoding_speed: u32,
    pub colour_speed: f32,
    pub zoom_change: f64,
    pub smooth_camera: bool,
    pub encoder: Encoder,
    #[serde(skip, default = "default_ffmpeg")]
    pub ffmpeg: String,
    pub output: String,
    #[serde(default)]
    pub checkpoints: bool,
}

fn default_ffmpeg() -> String {
    "ffmpeg".into()
}

fn one_pass() -> u32 {
    1
}

impl Default for VideoOptions {
    fn default() -> Self {
        let root = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        Self {
            draft_content: None,
            width: 1920,
            height: 1080,
            fps: 30,
            seconds: 10.0,
            repeat_count: one_pass(),
            ping_pong: false,
            blend_frames: 0,
            iterations: 600,
            samples: 1,
            quality: 20,
            encoding_speed: 3,
            colour_speed: 0.04,
            zoom_change: 0.0,
            smooth_camera: true,
            encoder: Encoder::Software,
            ffmpeg: default_ffmpeg(),
            checkpoints: false,
            output: root
                .join("Videos")
                .join("GenBrot")
                .join(format!("genbrot-{stamp}.mp4"))
                .to_string_lossy()
                .into_owned(),
        }
    }
}

pub const MAX_WIDTH: u32 = 7680;
pub const MAX_HEIGHT: u32 = 4320;

impl VideoOptions {
    pub fn draft_needs_bars(&self) -> bool {
        self.width * 64 > self.height * 854 || self.height * 64 > self.width * 480
    }

    fn size_draft(&mut self, pad: bool) {
        let (w, h) = (f64::from(self.width), f64::from(self.height));
        let scale = (854. / w).min(480. / h).min(1.);
        self.draft_content = None;
        if pad && self.draft_needs_bars() {
            // Round the short edge first. Deriving the long edge from it
            // avoids stretching panoramas only a few pixels high or wide.
            let short = (w.min(h) * scale).floor().max(1.);
            let factor = short / w.min(h);
            let content = [(w * factor).round() as u32, (h * factor).round() as u32];
            self.width = content[0].max(64).next_multiple_of(2);
            self.height = content[1].max(64).next_multiple_of(2);
            self.draft_content = Some(content);
        } else {
            let scale = scale.max(64. / w.min(h));
            self.width = ((w * scale / 2.).round() as u32 * 2).max(64);
            self.height = ((h * scale / 2.).round() as u32 * 2).max(64);
        }
    }

    pub fn timing(&self) -> Timing {
        Timing {
            fps: self.fps,
            seconds: self.seconds,
        }
    }

    pub fn repeats(&self) -> Repeats {
        Repeats {
            count: self.repeat_count,
            ping_pong: self.ping_pong,
        }
    }

    pub fn output_frames(&self) -> u32 {
        self.repeats().frames(self.timing())
    }

    pub fn output_seconds(&self) -> f64 {
        f64::from(self.output_frames()) / f64::from(self.fps.max(1))
    }

    pub fn validate_settings(&self) -> Result<(), String> {
        if !(64..=MAX_WIDTH).contains(&self.width)
            || !(64..=MAX_HEIGHT).contains(&self.height)
            || !self.width.is_multiple_of(2)
            || !self.height.is_multiple_of(2)
        {
            return Err("Video width and height must be even and within 64–7680 × 64–4320.".into());
        }
        if !self.timing().is_valid()
            || self.blend_frames > self.timing().last_frame()
            || !(1..=MAX_REPEATS).contains(&self.repeat_count)
            || !(32..=500_000).contains(&self.iterations)
            || !(1..=8).contains(&self.samples)
            || self.quality > 51
            || !(1..=5).contains(&self.encoding_speed)
            || !(-1.0..=1.0).contains(&self.colour_speed)
            || !(-200.0..=200.0).contains(&self.zoom_change)
        {
            return Err("Some video settings are outside the supported range.".into());
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct VideoRequest {
    pub options: VideoOptions,
    pub backend: Backend,
    pub start: View,
    pub end: View,
    pub colours: ColourSettings,
    pub formula: Option<Formula>,
    pub tracks: Tracks,
}

impl VideoRequest {
    pub fn make_draft(&mut self) -> Result<(), String> {
        self.make_draft_with_bars(true)
    }

    pub fn make_draft_with_bars(&mut self, pad: bool) -> Result<(), String> {
        validate_output_name(&self.options.output)?;
        self.options.validate_settings()?;
        let options = &mut self.options;
        options.size_draft(pad);
        let ratio = options.blend_frames as f64 / options.timing().frames() as f64;
        let total = options.output_seconds();
        options.fps = options.fps.min(15);
        options.fit_duration(total);
        options.blend_frames = ((ratio * f64::from(options.timing().frames())).round() as u32)
            .min(options.timing().last_frame());
        options.samples = 1;
        options.quality = 26;
        options.encoding_speed = 2;
        options.checkpoints = false;
        let output = Path::new(options.output.trim());
        let stem = output
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("mandelbrot");
        let mut draft = output.with_file_name(format!("{stem}-draft.mp4"));
        if draft.exists() {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            draft = output.with_file_name(format!("{stem}-draft-{stamp}.mp4"));
        }
        options.output = draft.to_string_lossy().into_owned();
        Ok(())
    }

    pub fn timing(&self) -> Timing {
        self.options.timing()
    }

    pub fn camera_within_formula_limit(&self) -> bool {
        self.formula.is_none()
            || [self.start.zoom, self.end.zoom]
                .iter()
                .all(|zoom| (0.0..=MAX_FORMULA_ZOOM).contains(zoom))
    }

    pub fn geometry_at(&self, position: Position) -> (View, Option<Formula>) {
        let mut formula = self.formula.clone();
        if let Some(formula) = &mut formula {
            self.tracks.apply(formula, position);
        }
        let t = position.fraction();
        let t = if self.options.smooth_camera {
            Interpolation::Smooth.apply(t)
        } else {
            t
        };
        (self.start.interpolate(&self.end, t), formula)
    }

    fn static_geometry(&self) -> bool {
        same_view(&self.start, &self.end) && !self.tracks.varies()
    }

    pub fn frame_request(&self, position: Position) -> RenderRequest {
        let (view, formula) = self.geometry_at(position);
        let [width, height] = self
            .options
            .draft_content
            .unwrap_or([self.options.width, self.options.height]);
        RenderRequest {
            camera_aspect: None,
            generation: 1,
            view,
            formula,
            width: width as usize,
            height: height as usize,
            max_iterations: self.options.iterations,
            samples: self.options.samples,
        }
    }

    fn cache_geometry(&self) -> bool {
        self.options.draft_content.is_none()
            && self.static_geometry()
            && self.options.width as usize
                * self.options.height as usize
                * self.options.samples.pow(2)
                * 4
                <= CACHE_BYTES
    }

    // A strip never changes the camera or sample grid. Checkpoints and
    // crossfades only need the final RGBA, never an entire sample field.
    pub fn write_frame(
        &self,
        position: Position,
        control: &VideoControl,
        out: &mut impl Write,
    ) -> Result<String, String> {
        let job = self.frame_request(position);
        job.check_precision()?;
        let renderer = fractal::RowRenderer::new(self.backend, &job, &control.generation);
        let colours = self.frame_colours(position);
        if self.options.draft_content.is_some() {
            // Padding is confined to small drafts. The full-size camera and
            // export settings stay untouched, including the preview aspect.
            let field = renderer
                .render(0..job.height, false)
                .ok_or("Export cancelled.")?;
            let pixels = fractal::colourise(&field, &colours);
            let (w, h) = (self.options.width as usize, self.options.height as usize);
            let (x, y) = ((w - job.width) / 2, (h - job.height) / 2);
            let mut padded = [0u8, 0, 0, 255].repeat(w * h);
            for (row, src) in pixels.chunks_exact(4 * job.width).enumerate() {
                let base = ((row + y) * w + x) * 4;
                padded[base..base + src.len()].copy_from_slice(src);
            }
            if control.is_cancelled() {
                return Err("Export cancelled.".into());
            }
            out.write_all(&padded)
                .map_err(|e| format!("Could not write draft. {e}"))?;
            return Ok(field.renderer);
        }
        let rows = fractal::strip_height(job.width, job.samples);
        let mut backend = String::new();
        for start in (0..job.height).step_by(rows) {
            let field = renderer
                .render(start..(start + rows).min(job.height), false)
                .ok_or("Export cancelled.")?;
            if backend.is_empty() {
                backend.clone_from(&field.renderer);
            } else if backend != field.renderer {
                backend = "Mixed CPU and GPU".into();
            }
            let pixels = fractal::colourise(&field, &colours);
            drop(field);
            if control.is_cancelled() {
                return Err("Export cancelled.".into());
            }
            out.write_all(&pixels)
                .map_err(|e| format!("Could not write frame pixels. {e}"))?;
        }
        Ok(backend)
    }

    pub fn pixels(
        &self,
        position: Position,
        control: &VideoControl,
    ) -> Result<(Vec<u8>, String), String> {
        let mut pixels =
            Vec::with_capacity(self.options.width as usize * self.options.height as usize * 4);
        let renderer = self.write_frame(position, control, &mut pixels)?;
        Ok((pixels, renderer))
    }

    pub fn render_frame(
        &self,
        position: Position,
        control: &VideoControl,
    ) -> Result<Rendered, String> {
        let job = self.frame_request(position);
        job.check_precision()?;
        fractal::render_on(self.backend, &job, &control.generation, false)
            .ok_or_else(|| "Export cancelled.".into())
    }

    pub fn frame_colours(&self, position: Position) -> ColourSettings {
        colour_at(
            &self.colours,
            self.options.colour_speed,
            self.timing().seconds_at(position),
        )
    }
}

pub fn colour_at(colours: &ColourSettings, speed: f32, seconds: f64) -> ColourSettings {
    let mut colours = colours.clone();
    colours.phase = (f64::from(colours.phase) + f64::from(speed) * seconds).rem_euclid(1.0) as f32;
    colours
}

pub struct VideoControl {
    cancelled: AtomicBool,
    pub checkpoint_ready: AtomicBool,
    pub recovered: Mutex<Option<PathBuf>>,
    pub generation: AtomicU64,
    finished: Mutex<bool>,
    wake: Condvar,
}

impl VideoControl {
    pub fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            checkpoint_ready: AtomicBool::new(false),
            recovered: Mutex::new(None),
            generation: AtomicU64::new(1),
            finished: Mutex::new(false),
            wake: Condvar::new(),
        }
    }
    pub fn cancel(&self) {
        let _guard = self
            .finished
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.cancelled.store(true, Ordering::Relaxed);
        self.generation.store(2, Ordering::Relaxed);
        self.wake.notify_all();
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
    fn finish(&self) {
        if let Ok(mut finished) = self.finished.lock() {
            *finished = true;
        }
        self.wake.notify_all();
    }
}

pub fn validate_render(request: &VideoRequest) -> Result<(), String> {
    if !request.camera_within_formula_limit() {
        return Err("A camera capture exceeds the custom formula zoom limit. Clear it or capture a new view.".into());
    }
    request.options.validate_settings()
}

fn validate_output_name(output: &str) -> Result<(), String> {
    let path = Path::new(output.trim());
    publication::validate_name(path)?;
    if path.file_stem().is_none()
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
    {
        return Err("Choose an output filename ending in .mp4.".into());
    }
    Ok(())
}

pub(crate) fn validate(request: &VideoRequest) -> Result<(), String> {
    validate_render(request)?;
    let options = &request.options;
    if options.ffmpeg.trim().is_empty() || options.output.trim().is_empty() {
        return Err("Enter an FFmpeg executable and an output filename.".into());
    }
    let path = Path::new(options.output.trim());
    validate_output_name(&options.output)?;
    if path.exists() {
        return Err("The output file already exists. Choose a new filename.".into());
    }
    Ok(())
}

pub fn scan_frames(request: &VideoRequest, control: &VideoControl) -> Result<String, String> {
    validate_render(request)?;
    validate_output_name(&request.options.output)?;
    checkpoint::Checkpoints::scan(request, control)
}

pub fn format_duration(value: Duration) -> String {
    let seconds = value.as_secs_f64().ceil() as u64;
    match seconds {
        0..=59 => format!("{seconds}s"),
        60..=3599 => format!("{}m {:02}s", seconds / 60, seconds % 60),
        _ => format!("{}h {:02}m", seconds / 3600, (seconds / 60) % 60),
    }
}

pub fn estimate(request: &VideoRequest, control: &VideoControl) -> Result<String, String> {
    validate_render(request)?;
    let timing = request.timing();
    let setup = Instant::now();
    let reusable = request
        .cache_geometry()
        .then(|| request.render_frame(Position::START, control))
        .transpose()?;
    let mut fixed = if reusable.is_some() {
        setup.elapsed()
    } else {
        Duration::ZERO
    };
    let mut fastest = Duration::MAX;
    let mut slowest = Duration::ZERO;
    let mut measured_on_gpu = false;
    let mut measured_on_cpu = false;
    let mut processor = String::new();
    let mut positions = [0, timing.last_frame() / 2, timing.last_frame()]
        .into_iter()
        .peekable();
    let mut measured = 0;
    while let Some(frame) = positions.next() {
        if positions.peek() == Some(&frame) {
            continue;
        }
        if control.is_cancelled() {
            return Err("Estimate cancelled.".into());
        }
        let mut start = Instant::now();
        let position = timing.position(frame);
        let colours = request.frame_colours(position);
        if let Some(field) = &reusable {
            processor.clone_from(&field.renderer);
            drop(fractal::colourise(field, &colours));
        } else {
            processor = request.write_frame(position, control, &mut std::io::sink())?;
            if !measured_on_gpu && processor.starts_with("GPU") {
                let cold_time = start.elapsed();
                start = Instant::now();
                processor = request.write_frame(position, control, &mut std::io::sink())?;
                fixed += cold_time.saturating_sub(start.elapsed());
            }
        }
        let uses_gpu = processor.starts_with("GPU");
        measured_on_gpu |= uses_gpu;
        measured_on_cpu |= !uses_gpu;
        let elapsed = start.elapsed();
        fastest = fastest.min(elapsed);
        slowest = slowest.max(elapsed);
        measured += 1;
    }
    let count = f64::from(if request.options.checkpoints {
        timing.frames()
    } else {
        request.options.output_frames()
    });
    let low = format_duration(fixed + fastest.mul_f64(count));
    let high = format_duration(fixed + slowest.mul_f64(count));
    let duration = if low == high {
        format!("about {low}")
    } else {
        format!("{low}–{high}")
    };
    if measured_on_cpu && measured_on_gpu {
        processor = "GPU and CPU fallback".into();
    }
    Ok(format!(
        "Estimated render time {duration} · {processor} from {measured} sample frames. Encoding and checkpoint reads and writes add time."
    ))
}

pub struct ExportProgress {
    pub completed: u32,
    pub total: u32,
    pub reused: u32,
    pub remaining: Duration,
    pub renderer: String,
}

fn same_view(a: &View, b: &View) -> bool {
    a.re == b.re && a.im == b.im && a.zoom == b.zoom
}

// A wrapper or incorrectly selected executable can exit successfully without
// producing an MP4, leaving our originally empty temporary file in place.
fn check_mp4_header(path: &Path) -> Result<(), String> {
    use std::io::Seek;
    let mut file = std::fs::File::open(path).map_err(|e| format!("Cannot read video. {e}"))?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let invalid = "Incomplete MP4. Check the FFmpeg executable and output drive.";
    let (mut offset, mut movie, mut media) = (0u64, false, false);
    // Walk top-level boxes without reading a multi-gigabyte video into RAM.
    while offset < len {
        let mut header = [0; 8];
        file.seek(std::io::SeekFrom::Start(offset))
            .map_err(|_| invalid)?;
        file.read_exact(&mut header).map_err(|_| invalid)?;
        let kind = &header[4..];
        if offset == 0 && kind != b"ftyp" {
            return Err(invalid.into());
        }
        let (size, header_len) = match u32::from_be_bytes(header[..4].try_into().unwrap()) {
            0 => (len - offset, 8),
            1 => {
                let mut extended = [0; 8];
                file.read_exact(&mut extended).map_err(|_| invalid)?;
                (u64::from_be_bytes(extended), 16)
            }
            size => (u64::from(size), 8),
        };
        if size < header_len || size > len - offset || (offset == 0 && size < header_len + 8) {
            return Err(invalid.into());
        }
        movie |= kind == b"moov" && size >= header_len + 8;
        media |= kind == b"mdat" && size > header_len;
        offset += size;
    }
    if movie && media {
        Ok(())
    } else {
        Err(invalid.into())
    }
}

fn ffmpeg_command(options: &VideoOptions, temp_path: &Path, stderr: std::fs::File) -> Command {
    let mut cmd = Command::new(options.ffmpeg.trim());
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-y",
        "-f",
        "rawvideo",
        "-pixel_format",
        "rgba",
    ])
    .arg("-video_size")
    .arg(format!("{}x{}", options.width, options.height))
    .arg("-framerate")
    .arg(options.fps.to_string())
    .args(["-i", "pipe:0", "-an"]);
    configure_encoder(&mut cmd, options);
    cmd.args(["-pix_fmt", "yuv420p", "-movflags", "+faststart"])
        .arg(temp_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr));
    cmd
}

fn configure_encoder(cmd: &mut Command, options: &VideoOptions) {
    match options.encoder {
        Encoder::Software => {
            let speed = ["ultrafast", "veryfast", "medium", "slow", "veryslow"]
                [(options.encoding_speed - 1) as usize];
            cmd.args(["-c:v", "libx264", "-preset", speed, "-crf"])
                .arg(options.quality.to_string());
        }
        Encoder::Nvidia => {
            cmd.args(["-c:v", "h264_nvenc", "-preset"])
                .arg(format!("p{}", options.encoding_speed))
                .args(["-rc", "vbr", "-cq"])
                .arg(options.quality.to_string())
                .args(["-b:v", "0"]);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
}

// TempPath's normal best-effort cleanup cannot report a locked output.
fn discard_temporary(path: tempfile::TempPath) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match std::fs::remove_file(&path) {
            Ok(()) => break,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            Err(error)
                if cfg!(windows)
                    && matches!(error.raw_os_error(), Some(5 | 32 | 33))
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(error) => {
                return Err(format!(
                    "Could not remove temporary file {}. {error}",
                    path.display()
                ));
            }
        }
    }
    Ok(())
}

fn monitor_cancellation(
    control: Arc<VideoControl>,
    child: Arc<Mutex<Child>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut finished = control
            .finished
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        while !*finished && !control.is_cancelled() {
            finished = control
                .wake
                .wait(finished)
                .unwrap_or_else(|error| error.into_inner());
        }
        // Give FFmpeg time to release its output after the writer closes stdin.
        // On Windows the configured executable can be a launcher, so killing
        // it immediately can leave its encoder holding the temporary file.
        if !*finished && control.is_cancelled() {
            let (finished, _) = control
                .wake
                .wait_timeout_while(finished, Duration::from_millis(500), |done| !*done)
                .unwrap_or_else(|error| error.into_inner());
            if *finished {
                return;
            }
            drop(finished);
            if let Ok(mut child) = child.lock() {
                let _ = child.kill();
            }
        }
    })
}

/// Reports completed frames. Caller should invoke this on a background thread.
pub fn export<F>(
    request: &VideoRequest,
    snapshot: Option<&crate::project::Project>,
    control: Arc<VideoControl>,
    mut progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(ExportProgress),
{
    validate(request)?;
    if control.is_cancelled() {
        return Err("Export cancelled.".into());
    }
    let options = &request.options;
    let checkpoints = options
        .checkpoints
        .then(|| checkpoint::Checkpoints::open(request))
        .transpose()?;
    if let (Some(store), Some(snapshot)) = (&checkpoints, snapshot) {
        store.save_snapshot(snapshot)?;
        control.checkpoint_ready.store(true, Ordering::Release);
    }
    let output = PathBuf::from(options.output.trim());
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| format!("Cannot create output folder: {e}"))?;
    let temporary = tempfile::Builder::new()
        .prefix(".mandelbrot-video-")
        .suffix(".mp4")
        .tempfile_in(parent)
        .map_err(|e| format!("Cannot create temporary video: {e}"))?
        .into_temp_path();
    let mut error_log =
        tempfile::tempfile().map_err(|e| format!("Cannot create FFmpeg log: {e}"))?;
    let stderr = error_log.try_clone().map_err(|e| e.to_string())?;
    let mut child = ffmpeg_command(options, &temporary, stderr)
        .spawn()
        .map_err(|e| format!("Could not start FFmpeg '{}': {e}", options.ffmpeg))?;
    let mut stdin = child.stdin.take().ok_or("Could not open FFmpeg input.")?;
    let child = Arc::new(Mutex::new(child));
    let monitor = monitor_cancellation(Arc::clone(&control), Arc::clone(&child));
    let timing = request.timing();
    let frames = options.output_frames();
    let cache = request.cache_geometry();
    let mut cached: Option<Rendered> = None;
    let mut last_report = Instant::now() - Duration::from_secs(1);
    let start = Instant::now();
    let mut reused = 0_u32;
    let mut renderer = String::new();
    let mut first = Vec::new();
    let rendering_result: Result<(), String> = (|| {
        for index in 0..frames {
            if control.is_cancelled() {
                return Err("Export cancelled.".into());
            }
            let source = options.repeats().source(timing, index);
            let position = timing.position(source);
            if !cache && checkpoints.is_none() && options.active_blend() == 0 {
                renderer = request.write_frame(position, &control, &mut stdin)?;
            } else {
                let mut rgba = if let Some(previous) =
                    checkpoints.as_ref().and_then(|store| store.read(source))
                {
                    reused += 1;
                    previous
                } else {
                    let pixels = if cache {
                        if cached.is_none() {
                            let field = request.render_frame(position, &control)?;
                            renderer.clone_from(&field.renderer);
                            cached = Some(field);
                        }
                        fractal::colourise(
                            cached.as_ref().unwrap(),
                            &request.frame_colours(position),
                        )
                    } else {
                        let (pixels, name) = request.pixels(position, &control)?;
                        renderer = name;
                        pixels
                    };
                    if let Some(store) = &checkpoints {
                        store.write(source, &pixels)?;
                    }
                    pixels
                };
                // Checkpoints hold original colours, so blend changes can reuse them.
                if index == 0 && options.active_blend() > 0 {
                    first.clone_from(&rgba);
                }
                let weight = options.blend_weight(source);
                if weight > 0. {
                    blend(&mut rgba, &first, weight);
                }
                stdin
                    .write_all(&rgba)
                    .map_err(|e| format!("FFmpeg stopped accepting frames: {e}"))?;
            }
            if last_report.elapsed() >= Duration::from_millis(100) || index + 1 == frames {
                progress(ExportProgress {
                    completed: index + 1,
                    total: frames,
                    reused,
                    remaining: start
                        .elapsed()
                        .mul_f64(f64::from(frames - index - 1) / f64::from(index + 1)),
                    renderer: renderer.clone(),
                });
                last_report = Instant::now();
            }
        }
        Ok(())
    })();
    drop(stdin);
    if rendering_result.is_err()
        && !control.is_cancelled()
        && let Ok(mut child) = child.lock()
    {
        let _ = child.kill();
    }
    let status = loop {
        let result = child
            .lock()
            .map_err(|_| "FFmpeg process lock failed.")?
            .try_wait();
        match result {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => break Err(format!("Could not wait for FFmpeg: {e}")),
        }
    };
    control.finish();
    let _ = monitor.join();
    if control.is_cancelled() {
        discard_temporary(temporary)?;
        return Err("Export cancelled.".into());
    }
    let status = status?;
    if !status.success() || rendering_result.is_err() {
        use std::io::{Seek, SeekFrom};
        let _ = error_log.seek(SeekFrom::Start(0));
        let mut message = String::new();
        let _ = error_log.take(16_384).read_to_string(&mut message);
        let explanation = message.trim();
        return Err(if explanation.is_empty() {
            rendering_result
                .err()
                .unwrap_or_else(|| format!("FFmpeg exited with {status}."))
        } else {
            format!("FFmpeg: {explanation}")
        });
    }
    rendering_result?;
    check_mp4_header(&temporary)?;
    publication::publish(temporary, output, &control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_projects_play_once_and_repeat_settings_round_trip() {
        let mut old = serde_json::to_value(VideoOptions::default()).unwrap();
        old.as_object_mut().unwrap().remove("repeat_count");
        old.as_object_mut().unwrap().remove("ping_pong");
        let mut options: VideoOptions = serde_json::from_value(old).unwrap();
        assert_eq!(options.repeat_count, 1);
        assert!(!options.ping_pong);
        for count in [0, MAX_REPEATS + 1] {
            options.repeat_count = count;
            assert!(options.validate_settings().is_err());
        }
        options.repeat_count = 3;
        options.ping_pong = true;
        assert!(options.validate_settings().is_ok());
        let restored: VideoOptions =
            serde_json::from_value(serde_json::to_value(&options).unwrap()).unwrap();
        assert!(options == restored);
        assert_eq!(restored.output_frames(), 1794);
        assert_eq!(restored.output_seconds(), 59.8);
    }

    #[test]
    fn empty_and_non_mp4_files_cannot_be_published() {
        let file = tempfile::NamedTempFile::new().unwrap();
        assert!(check_mp4_header(file.path()).is_err());
        std::fs::write(file.path(), b"\0\0\0\x20ftypisom").unwrap();
        assert!(check_mp4_header(file.path()).is_err());
        std::fs::write(file.path(), b"not an mp4 header").unwrap();
        assert!(check_mp4_header(file.path()).is_err());
    }

    #[test]
    #[ignore = "requires FFmpeg with libx264"]
    fn repeated_mp4_decodes_in_ping_pong_order_and_reuses_only_forward_frames() {
        let dir = tempfile::tempdir().unwrap();
        let options = VideoOptions {
            width: 64,
            height: 64,
            fps: 4,
            seconds: 1.0,
            iterations: 64,
            quality: 0,
            repeat_count: 2,
            ping_pong: true,
            checkpoints: true,
            output: dir.path().join("loop.mp4").to_string_lossy().into_owned(),
            ..Default::default()
        };
        let request = VideoRequest {
            backend: Backend::Cpu,
            options,
            start: View::default(),
            end: View {
                zoom: 1.0,
                ..Default::default()
            },
            colours: ColourSettings::default(),
            formula: None,
            tracks: Tracks::default(),
        };
        let mut summary = (0, 0, 0);
        let path = export(&request, None, Arc::new(VideoControl::new()), |progress| {
            summary = (progress.completed, progress.total, progress.reused);
        })
        .unwrap();
        assert_eq!(summary, (12, 12, 8));
        let decoded = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(path)
            .args(["-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1"])
            .output()
            .unwrap();
        assert!(
            decoded.status.success(),
            "{}",
            String::from_utf8_lossy(&decoded.stderr)
        );
        let frames: Vec<_> = decoded.stdout.chunks(64 * 64 * 3).collect();
        assert_eq!(frames.len(), 12);
        for (frame, source) in [0, 1, 2, 3, 2, 1, 0, 1, 2, 3, 2, 1].into_iter().enumerate() {
            assert!(frames[frame] == frames[source]);
        }
        assert!(frames.windows(2).all(|pair| pair[0] != pair[1]));
    }

    #[test]
    fn rejects_odd_dimensions_and_existing_output() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("existing.mp4");
        std::fs::write(&path, b"keep me").unwrap();
        let mut options = VideoOptions {
            output: path.to_string_lossy().into_owned(),
            ..Default::default()
        };
        let mut request = VideoRequest {
            backend: Backend::Cpu,
            options: options.clone(),
            start: View::default(),
            end: View::default(),
            colours: ColourSettings::default(),
            formula: None,
            tracks: Tracks::default(),
        };
        assert!(validate(&request).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"keep me");
        options.output = directory
            .path()
            .join("new.mp4")
            .to_string_lossy()
            .into_owned();
        options.width = 101;
        request.options = options;
        assert!(validate(&request).is_err());
    }

    #[test]
    fn camera_interpolation_retains_deep_offsets() {
        let start = crate::app::deep_preset();
        let mut end = start.clone();
        end.translate(start.span(), -start.span());
        end.zoom += 2.0;
        let halfway = start.interpolate(&end, 0.5);
        assert_ne!(halfway.re, start.re);
        assert_ne!(halfway.re, end.re);
        assert_eq!(halfway.re.to_f64(), start.re.to_f64());
        assert!((halfway.zoom - (start.zoom + 1.0)).abs() < 1e-12);
    }

    #[test]
    fn missing_ffmpeg_reports_error_without_creating_output() {
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("video.mp4");
        let options = VideoOptions {
            width: 64,
            height: 64,
            fps: 1,
            seconds: 1.0,
            output: output.to_string_lossy().into_owned(),
            ffmpeg: directory
                .path()
                .join("missing-ffmpeg.exe")
                .to_string_lossy()
                .into_owned(),
            ..Default::default()
        };
        let request = VideoRequest {
            backend: Backend::Cpu,
            options,
            start: View::default(),
            end: View::default(),
            colours: ColourSettings::default(),
            formula: None,
            tracks: Tracks::default(),
        };
        let error = export(&request, None, Arc::new(VideoControl::new()), |_| {}).unwrap_err();
        assert!(error.contains("Could not start FFmpeg"));
        assert!(!output.exists());
    }

    #[test]
    fn strips_match_the_full_camera_and_palette_and_stop_on_cancel() {
        let request = VideoRequest {
            backend: Backend::Cpu,
            start: View::default(),
            end: View {
                zoom: 0.3,
                ..View::default()
            },
            options: VideoOptions {
                width: 64,
                height: 524,
                iterations: 64,
                samples: 3,
                ..Default::default()
            },
            colours: ColourSettings::default(),
            formula: None,
            tracks: Tracks::default(),
        };
        let control = VideoControl::new();
        let pos = request.timing().position(3);
        let full = request.render_frame(pos, &control).unwrap();
        let expected = fractal::colourise(&full, &request.frame_colours(pos));
        let (pixels, processor) = request.pixels(pos, &control).unwrap();
        assert!(pixels == expected);
        assert_eq!(processor, full.renderer);
        control.cancel();
        assert!(
            request
                .write_frame(pos, &control, &mut std::io::sink())
                .is_err()
        );
    }

    fn draft_request(dir: &Path, width: u32, height: u32) -> VideoRequest {
        VideoRequest {
            options: VideoOptions {
                width,
                height,
                seconds: 1.,
                fps: 1,
                iterations: 64,
                output: dir
                    .join(format!("test-{width}-{height}.mp4"))
                    .to_string_lossy()
                    .into_owned(),
                ..Default::default()
            },
            backend: Backend::Cpu,
            start: View::default(),
            end: View::default(),
            colours: Default::default(),
            formula: None,
            tracks: Default::default(),
        }
    }

    #[test]
    fn draft_bounds_and_bars_preserve_the_frame() {
        let dir = tempfile::tempdir().unwrap();
        for (width, height) in [
            (3840, 64),
            (64, 3840),
            (7680, 64),
            (64, 4320),
            (1920, 1080),
            (128, 64),
            (64, 64),
        ] {
            let original = draft_request(dir.path(), width, height);
            let mut draft = original.clone();
            draft.make_draft().unwrap();
            let o = &draft.options;
            o.validate_settings().unwrap();
            assert!(o.width <= 854 && o.height <= 480);
            assert_eq!(
                (original.options.width, original.options.height),
                (width, height)
            );
            if width.min(height) >= 1080 || width.max(height) <= 128 {
                assert!(o.draft_content.is_none());
                continue;
            }
            let [cw, ch] = o.draft_content.unwrap();
            let ratio = f64::from(cw * height) / f64::from(ch * width);
            assert!((ratio - 1.).abs() < 0.002);
            let control = VideoControl::new();
            let (rgba, _) = draft.pixels(Position::START, &control).unwrap();
            let field = draft.render_frame(Position::START, &control).unwrap();
            let inner = fractal::colourise(&field, &draft.frame_colours(Position::START));
            let x = (o.width - cw) / 2;
            let y = (o.height - ch) / 2;
            assert_eq!(rgba.len(), (o.width * o.height * 4) as usize);
            for row in 0..o.height {
                for col in 0..o.width {
                    let at = ((row * o.width + col) * 4) as usize;
                    let pixel = &rgba[at..at + 4];
                    if (y..y + ch).contains(&row) && (x..x + cw).contains(&col) {
                        let src = (((row - y) * cw + col - x) * 4) as usize;
                        assert_eq!(pixel, &inner[src..src + 4]);
                    } else {
                        assert_eq!(pixel, [0, 0, 0, 255]);
                    }
                }
            }
            let mut unpadded = original.clone();
            unpadded.make_draft_with_bars(false).unwrap();
            assert!(unpadded.options.draft_content.is_none());
            assert_eq!(
                (unpadded.options.width, unpadded.options.height),
                (width, height)
            );
        }
    }

    #[test]
    #[ignore = "requires FFmpeg with libx264"]
    fn extreme_drafts_encode_and_decode_at_reduced_sizes() {
        let dir = tempfile::tempdir().unwrap();
        for (width, height, expected) in [(3840, 64, (840, 64)), (64, 3840, (64, 480))] {
            let mut req = draft_request(dir.path(), width, height);
            req.make_draft().unwrap();
            assert_eq!((req.options.width, req.options.height), expected);
            let path = export(&req, None, Arc::new(VideoControl::new()), |_| {}).unwrap();
            let decoded = Command::new("ffmpeg")
                .args(["-v", "error", "-i"])
                .arg(path)
                .args([
                    "-frames:v",
                    "1",
                    "-f",
                    "image2pipe",
                    "-vcodec",
                    "png",
                    "pipe:1",
                ])
                .output()
                .unwrap();
            assert!(
                decoded.status.success(),
                "{}",
                String::from_utf8_lossy(&decoded.stderr)
            );
            let frame = image::load_from_memory(&decoded.stdout)
                .unwrap()
                .into_rgb8();
            assert_eq!(frame.dimensions(), expected);
            assert!(frame.get_pixel(0, 0).0.iter().all(|v| *v <= 8));
            assert!(frame.pixels().any(|p| p.0.iter().any(|v| *v > 16)));
        }
    }

    #[test]
    fn eight_by_eight_sampling_obeys_the_memory_limit() {
        let directory = tempfile::tempdir().unwrap();
        let options = VideoOptions {
            width: 2160,
            height: 2160,
            samples: 8,
            output: directory
                .path()
                .join("new.mp4")
                .to_string_lossy()
                .into_owned(),
            ..Default::default()
        };
        let mut request = VideoRequest {
            backend: Backend::Cpu,
            options,
            start: View::default(),
            end: View::default(),
            colours: ColourSettings::default(),
            formula: None,
            tracks: Tracks::default(),
        };
        assert!(validate(&request).is_ok());
        request.options.width = 7680;
        request.options.height = 4320;
        assert!(validate(&request).is_ok());
        assert!(!request.cache_geometry());
        let rows = fractal::strip_height(7680, 8);
        assert!(rows > 0 && rows * 7680 * 8 * 8 * 4 <= fractal::STRIP_BYTES);
        request.options.samples = 9;
        assert!(validate(&request).is_err());
    }

    #[test]
    fn equal_keys_use_the_same_field_in_all_paths() {
        let dir = tempfile::tempdir().unwrap();
        let mut q = draft_request(dir.path(), 64, 64);
        q.options.fps = 11;
        q.options.colour_speed = 0.;
        let mut f = crate::formula::JULIA.settings();
        f.seed = "a".into();
        f.recurrence = "z".into();
        f.escape_radius = 0.3;
        let p = f.compile().unwrap();
        q.formula = Some(f.snapshot(&p));
        for pos in [Position::START, Position::END] {
            q.tracks.set_key("a", pos, 0.3).unwrap();
        }
        assert!(q.cache_geometry());
        let c = VideoControl::new();
        let first = q.pixels(Position::START, &c).unwrap().0;
        q.options.draft_content = Some([64, 64]);
        assert!(!q.cache_geometry());
        for i in 0..11 {
            let position = q.timing().position(i);
            assert_eq!(q.geometry_at(position).1.unwrap().parameter(0), Some(0.3));
            let mut bytes = Vec::new();
            q.write_frame(position, &c, &mut bytes).unwrap();
            assert_eq!(bytes, first);
        }
    }

    #[test]
    fn inspect_checkpoints_counts_slots_and_rejects_stale_renderers() {
        let dir = tempfile::tempdir().unwrap();
        let mut request = draft_request(dir.path(), 64, 64);
        request.options.fps = 3;
        request.options.checkpoints = true;
        let c = VideoControl::new();
        assert!(scan_frames(&request, &c).unwrap().contains("3 missing"));
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        let store = checkpoint::Checkpoints::open(&request).unwrap();
        store.write(0, &vec![0; 64 * 64 * 4]).unwrap();
        drop(store);
        let folder = PathBuf::from(format!("{}.frames", request.options.output));
        std::fs::write(folder.join("frame-00001.png"), b"corrupt").unwrap();
        let summary = scan_frames(&request, &c).unwrap();
        assert!(
            summary.contains("1 verified · 1 missing · 1 corrupt · 2 of 3"),
            "{summary}"
        );
        let file = folder.join("settings.json");
        let mut data: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        data["renderer_revision"] = 3.into();
        std::fs::write(file, serde_json::to_vec(&data).unwrap()).unwrap();
        assert!(scan_frames(&request, &c).is_err());
    }

    #[test]
    #[ignore = "requires FFmpeg"]
    fn publish_conflict_recovers_a_real_clip_without_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let req = draft_request(dir.path(), 64, 64);
        let target = PathBuf::from(&req.options.output);
        let control = Arc::new(VideoControl::new());
        let error = export(&req, None, control.clone(), |_| {
            std::fs::write(&target, b"other").unwrap()
        })
        .unwrap_err();
        let kept = control.recovered.lock().unwrap().clone().unwrap();
        assert!(error.contains(&kept.display().to_string()));
        assert!(save_recovered(&kept, &target).is_err());
        assert_eq!(std::fs::read(target).unwrap(), b"other");
        let fresh = dir.path().join("recovered.mp4");
        save_recovered(&kept, &fresh).unwrap();
        assert_eq!(std::fs::read(kept).unwrap(), std::fs::read(fresh).unwrap());
    }
}
