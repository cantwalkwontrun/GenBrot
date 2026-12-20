use super::VideoRequest;
use crate::project::Project;

fn validate_snapshot(mut project: Project, folder: &Path) -> Result<(), String> {
    let req = project.checkpoint_request()?;
    if !project.video.checkpoints
        || !Checkpoints::compatible(folder, &Checkpoints::manifest(&req)?)?
    {
        return Err("Resume project does not match these frames.".into());
    }
    Ok(())
}

pub(super) fn resume_status(request: &VideoRequest) -> Result<&'static str, String> {
    let folder = super::checkpoint_dir(&request.options.output);
    let path = folder.join("resume.mandelbrot");
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok("No resume project yet");
    }
    Project::read(&path)
        .and_then(|p| validate_snapshot(p, &folder))
        .map_err(|e| format!("Cannot use resume.mandelbrot. {e}"))?;
    Ok("Resume project verified")
}

// Only the explicit repair action can replace a damaged snapshot. Recheck
// the manifest and the original under the checkpoint lock before publishing.
#[cfg(test)]
pub(crate) fn repair_resume(request: &VideoRequest, project: &Project) -> Result<PathBuf, String> {
    repair_with_progress(request, project, &super::VideoControl::new(), |_, _| {})
}
pub(crate) fn repair_with_progress(
    request: &VideoRequest,
    project: &Project,
    control: &super::VideoControl,
    mut progress: impl FnMut(u64, u64),
) -> Result<PathBuf, String> {
    use std::io::Read;
    if !Checkpoints::inspect(request)? {
        return Err("Checkpoint folder no longer matches.".into());
    }
    let store = Checkpoints::open(request)?;
    validate_snapshot(project.clone(), &store.folder)?;
    if resume_status(request).is_ok() {
        return Err("Resume project changed. Check again.".into());
    }
    let path = store.folder.join("resume.mandelbrot");
    let mut source = File::open(&path).map_err(|e| e.to_string())?;
    let mut backup = tempfile::Builder::new()
        .prefix("resume-original-")
        .suffix(".bak")
        .tempfile_in(&store.folder)
        .map_err(|e| e.to_string())?;
    let total = source.metadata().map_err(|e| e.to_string())?.len();
    let mut copied = 0;
    let mut buf = vec![0; 1024 * 1024];
    progress(0, total);
    loop {
        if control.is_cancelled() {
            return Err("Repair cancelled. Original retained.".into());
        }
        let n = source.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        backup.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        copied += n as u64;
        progress(copied, total);
    }
    if copied != total {
        return Err("Resume file changed during backup.".into());
    }
    backup.as_file().sync_all().map_err(|e| e.to_string())?;
    drop(source);
    let (_, saved) = backup.keep().map_err(|e| e.error.to_string())?;
    if control.is_cancelled() {
        return Err("Repair cancelled. Original retained.".into());
    }
    if Project::read(&saved)
        .and_then(|p| validate_snapshot(p, &store.folder))
        .is_ok()
    {
        return Err(format!(
            "Resume project changed before backup. Repair stopped. Backup at {}",
            saved.display()
        ));
    }
    // Claim the current file before replacing it. A concurrent editor can
    // still create a new resume file, so publish only into an empty slot.
    let staged = tempfile::NamedTempFile::new_in(&store.folder)
        .map_err(|e| e.to_string())?
        .into_temp_path();
    project.write(&staged)?;
    validate_snapshot(Project::read(&staged)?, &store.folder)?;
    let mut access = OpenOptions::new();
    access.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        access.share_mode(1 | 4); // FILE_SHARE_READ | FILE_SHARE_DELETE, deny writers
    }
    let guard = access
        .open(&path)
        .map_err(|e| format!("Resume project busy. Backup at {}. {e}", saved.display()))?;
    let compare = |mut current: File| -> Result<(), String> {
        let mut original = File::open(&saved).map_err(|e| e.to_string())?;
        let mut buf = vec![0; 65536];
        let mut other = vec![0; 65536];
        loop {
            if control.is_cancelled() {
                return Err("Repair cancelled".into());
            }
            let n = original.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 && current.read(&mut other).map_err(|e| e.to_string())? == 0 {
                return Ok(());
            }
            if n == 0 || current.read_exact(&mut other[..n]).is_err() || buf[..n] != other[..n] {
                return Err(format!(
                    "Resume project changed. Repair stopped. Original backup at {}",
                    saved.display()
                ));
            }
        }
    };
    compare(guard.try_clone().map_err(|e| e.to_string())?)?;
    let displaced = saved.with_extension("current.bak");
    std::fs::rename(&path, &displaced).map_err(|e| e.to_string())?;
    let result = access
        .open(&displaced)
        .map_err(|e| e.to_string())
        .and_then(compare)
        .and_then(|()| {
            staged
                .persist_noclobber(&path)
                .map_err(|e| e.error.to_string())
        });
    if let Err(e) = result {
        if std::fs::hard_link(&displaced, &path).is_err() {
            return Err(format!(
                "{e}. Preserved prior resume at {}",
                displaced.display()
            ));
        }
        let _ = std::fs::remove_file(&displaced);
        return Err(e);
    }
    drop(guard);
    std::fs::remove_file(&displaced).map_err(|e| e.to_string())?;
    validate_snapshot(Project::read(&path)?, &store.folder)?;
    Ok(saved)
}
use crate::project::SavedView;
use image::ImageEncoder;
use std::fs::{File, OpenOptions};
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};

pub(super) struct Checkpoints {
    folder: PathBuf,
    width: u32,
    height: u32,
    settings_crc: u32,
    _lock: File,
}

impl Checkpoints {
    fn manifest(request: &VideoRequest) -> Result<Vec<u8>, String> {
        let options = &request.options;
        // Match the mathematical input and the frame grid, independently of encoding settings.
        let mut colours = request.colours.clone();
        if colours.palette != crate::fractal::Palette::Custom {
            colours.custom.clear();
        }
        let cam = &mut colours.camera;
        if !cam.animate {
            cam.axes[3..].copy_from_slice(&crate::cinema::Camera::default().axes[3..]);
        }
        if !cam.recorded || cam.keys.is_empty() {
            cam.recorded = false;
            cam.keys.clear();
            cam.shortest = false;
        } else {
            cam.axes[..3].copy_from_slice(&[0., 0., 1.]);
        }
        let fx = &mut colours.effects;
        if !fx.enabled {
            *fx = Default::default();
        } else if fx.recorded && !fx.keys.is_empty() {
            let keys = std::mem::take(&mut fx.keys);
            *fx = crate::cinema::Effects {
                recorded: true,
                enabled: true,
                hold: if keys.iter().any(|(_, k)| k[5] > 0.) {
                    fx.hold
                } else {
                    1
                },
                keys,
                ..Default::default()
            };
        } else {
            let levels = fx.base();
            *fx = if levels[15] == 0. || levels[..15].iter().all(|&v| v == 0.) {
                Default::default()
            } else {
                crate::cinema::Effects {
                    enabled: true,
                    mix: levels[15],
                    levels: std::array::from_fn(|i| levels[i]),
                    hold: if levels[5] > 0. { fx.hold } else { 1 },
                    ..Default::default()
                }
            };
        }
        let focal = options.focal_path
            && request.start.zoom != request.end.zoom
            && (request.start.re != request.end.re || request.start.im != request.end.im);
        let revised_fx = colours.effects.enabled
            && std::iter::once(colours.effects.base())
                .chain(colours.effects.keys.iter().map(|k| k.1))
                .any(|v| v[2] > 0. || v[14] > 0.);
        // Preview 7 normalises scaled log sums and whole-turn projections.
        let revised = request.formula.is_some()
            || colours.camera.keys.len() > 1
            || colours.effects.keys.len() > 1;
        serde_json::to_vec(&serde_json::json!({
            "frame_format": 3,
            "renderer_revision": if revised {17+u32::from(focal)}else if focal || revised_fx {7 + u32::from(focal)} else {5},
            "returning_motion":colours.camera.animate && options.ping_pong,
            "backend": request.backend,
            "start": SavedView::from(&request.start),
            "end": SavedView::from(&request.end),
            "formula": request.formula.as_ref().map(|formula| formula.fingerprint()),
            "tracks": request.tracks,
            "colours": colours,
            "width": options.width,
            "height": options.height,
            "fps": options.fps,
            "seconds": if options.seconds.fract() == 0.0 {
                serde_json::json!(options.seconds as u32)
            } else {
                serde_json::json!(options.seconds)
            },
            "iterations": options.iterations,
            "samples": options.samples,
            "colour_speed": options.colour_speed,
            "smooth_camera": options.smooth_camera,
        }))
        .map_err(|error| error.to_string())
    }

    fn compatible(folder: &Path, manifest: &[u8]) -> Result<bool, String> {
        let path = folder.join("settings.json");
        if path.is_file() {
            let len = path.metadata().map_err(|e| e.to_string())?.len();
            // Keep old frame CRCs bound to the actual on-disk manifest.
            // Only ignore inactive custom stops for a built-in palette.
            let matches = || -> Result<bool, String> {
                if len > manifest.len() as u64 + 65536 {
                    return Ok(false);
                }
                let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                if bytes == manifest {
                    return Ok(true);
                }
                let Ok(mut old) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
                    return Ok(false);
                };
                let new: serde_json::Value =
                    serde_json::from_slice(manifest).map_err(|e| e.to_string())?;
                if new.pointer("/colours/custom") == Some(&serde_json::json!([]))
                    && let Some(stops) = old.pointer_mut("/colours/custom")
                {
                    *stops = serde_json::json!([]);
                }
                Ok(old == new)
            };
            if !matches()? {
                return Err("Saved frames use an older renderer or different settings. Start a fresh render with a new name to preserve them.".into());
            }
            return Ok(true);
        }
        if folder.exists() {
            for item in std::fs::read_dir(folder).map_err(|e| e.to_string())? {
                if item.map_err(|e| e.to_string())?.file_name() != "render.lock" {
                    return Err(
                        "The frames folder has no matching manifest. Choose a new name.".into(),
                    );
                }
            }
        }
        Ok(false)
    }

    pub fn inspect(request: &VideoRequest) -> Result<bool, String> {
        let folder = super::checkpoint_dir(&request.options.output);
        let lock = folder.join("render.lock");
        let _guard = if lock.try_exists().map_err(|e| e.to_string())? {
            let f = OpenOptions::new()
                .read(true)
                .write(true)
                .open(lock)
                .map_err(|e| e.to_string())?;
            f.try_lock()
                .map_err(|e| format!("Checkpoint folder is in use: {e}"))?;
            Some(f)
        } else {
            None
        };
        Self::compatible(&folder, &Self::manifest(request)?)
    }

    pub(super) fn scan(
        request: &VideoRequest,
        control: &super::VideoControl,
    ) -> Result<String, String> {
        super::validate_destination(&request.options)?;
        let count = request.timing().frames();
        if !Self::inspect(request)? {
            return Ok(format!("New render · {count} missing · {count} to render"));
        }
        let store = Self::open(request)?;
        let (mut usable, mut missing, mut corrupt) = (0, 0, 0);
        for i in 0..count {
            if control.is_cancelled() {
                return Err("Scan cancelled.".into());
            }
            let path = store.frame_path(i);
            if !path.exists() && !path.with_extension("crc").exists() {
                missing += 1;
            } else if store.read(i).is_some() {
                usable += 1;
            } else {
                corrupt += 1;
            }
        }
        let metadata = resume_status(request)
            .map(str::to_owned)
            .unwrap_or_else(|e| e);
        Ok(format!(
            "{metadata} · Compatible · {usable} verified · {missing} missing · {corrupt} corrupt · {} of {count} to render",
            missing + corrupt
        ))
    }

    pub fn open(request: &VideoRequest) -> Result<Self, String> {
        let options = &request.options;
        let folder = super::checkpoint_dir(&options.output);
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("Cannot create the checkpoint folder: {error}"))?;
        let folder = super::publication_path(&folder)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(folder.join("render.lock"))
            .map_err(|error| error.to_string())?;
        lock.try_lock()
            .map_err(|error| format!("Checkpoint folder is in use: {error}"))?;

        let manifest = Self::manifest(request)?;
        if !Self::compatible(&folder, &manifest)? {
            let manifest_path = folder.join("settings.json");
            let mut file = tempfile::NamedTempFile::new_in(&folder).map_err(|e| e.to_string())?;
            file.write_all(&manifest).map_err(|e| e.to_string())?;
            file.as_file().sync_all().map_err(|e| e.to_string())?;
            file.persist_noclobber(&manifest_path)
                .map_err(|e| e.error.to_string())?;
        }
        let manifest = std::fs::read(folder.join("settings.json")).map_err(|e| e.to_string())?;
        Ok(Self {
            folder,
            width: options.width,
            height: options.height,
            settings_crc: crc32fast::hash(&manifest),
            _lock: lock,
        })
    }

    pub fn save_snapshot(&self, project: &crate::project::Project) -> Result<(), String> {
        let path = self.folder.join("resume.mandelbrot");
        let validate = |snapshot| validate_snapshot(snapshot, &self.folder);
        // Repeat order and encoder settings can change while all source frames
        // remain compatible. Resume the most recently confirmed export.
        validate(project.clone())?;
        if path.try_exists().map_err(|e| e.to_string())? {
            validate(crate::project::Project::read(&path)?)?;
        }
        project.write(&path)?;
        validate(crate::project::Project::read(&path)?)
    }

    fn digest(&self, index: u32, pixels: &[u8]) -> [u8; 4] {
        // Only source-frame inputs enter the manifest. Repeats, blending and
        // encoder changes can still reuse the same verified source pixels.
        let mut crc = crc32fast::Hasher::new_with_initial(self.settings_crc);
        crc.update(&index.to_le_bytes());
        crc.update(pixels);
        crc.finalize().to_le_bytes()
    }

    fn frame_path(&self, index: u32) -> PathBuf {
        self.folder.join(format!("frame-{index:05}.png"))
    }

    pub fn read(&self, index: u32) -> Option<Vec<u8>> {
        let file = File::open(self.frame_path(index)).ok()?;
        let reader = BufReader::new(file);
        let mut image = image::ImageReader::with_format(reader, image::ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(self.width);
        limits.max_image_height = Some(self.height);
        limits.max_alloc = Some(16 * u64::from(self.width) * u64::from(self.height));
        image.limits(limits);
        let frame = image.decode().ok()?;
        if frame.width() != self.width || frame.height() != self.height {
            return None;
        }
        let pixels = frame.into_rgba8().into_raw();
        let mut digest = [0u8; 4];
        let mut sidecar = File::open(self.frame_path(index).with_extension("crc")).ok()?;
        if sidecar.metadata().ok()?.len() != digest.len() as u64 {
            return None;
        }
        std::io::Read::read_exact(&mut sidecar, &mut digest).ok()?;
        (digest == self.digest(index, &pixels)).then_some(pixels)
    }

    pub fn write(&self, index: u32, rgba: &[u8]) -> Result<(), String> {
        let mut file = tempfile::NamedTempFile::new_in(&self.folder)
            .map_err(|error| format!("Cannot create frame checkpoint: {error}"))?;
        use image::codecs::png::{CompressionType, FilterType, PngEncoder};
        PngEncoder::new_with_quality(
            file.as_file_mut(),
            CompressionType::Fast,
            FilterType::Adaptive,
        )
        .write_image(
            rgba,
            self.width,
            self.height,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|error| format!("Cannot write frame checkpoint: {error}"))?;
        file.as_file()
            .sync_all()
            .map_err(|error| error.to_string())?;
        file.persist(self.frame_path(index))
            .map_err(|error| error.error.to_string())?;
        crate::project::write_atomic(
            &self.frame_path(index).with_extension("crc"),
            &self.digest(index, rgba),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fractal::{Backend, View};
    use crate::video::{Encoder, VideoOptions};

    #[test]
    fn previous_release_manifest_cannot_mix_into_the_new_renderer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let previous = include_bytes!("legacy-v1.json");
        std::fs::write(&path, previous).unwrap();
        let mut current: serde_json::Value = serde_json::from_slice(previous).unwrap();
        current["frame_format"] = 3.into();
        current["renderer_revision"] = 4.into();
        let bytes = serde_json::to_vec(&current).unwrap();
        assert!(Checkpoints::compatible(dir.path(), &bytes).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), previous);
    }

    #[test]
    fn a_copied_frame_and_its_checksum_cannot_impersonate_another_slot_or_scene() {
        let dir = tempfile::tempdir().unwrap();
        let mut request = VideoRequest {
            backend: Backend::Cpu,
            start: View::default(),
            end: View::default(),
            colours: Default::default(),
            formula: None,
            tracks: Default::default(),
            options: VideoOptions {
                width: 64,
                height: 64,
                output: dir.path().join("one.mp4").to_string_lossy().into_owned(),
                ..Default::default()
            },
        };
        let source = Checkpoints::open(&request).unwrap();
        let pixels = [33, 75, 122, 255].repeat(64 * 64);
        source.write(0, &pixels).unwrap();
        request.start.zoom = 0.25;
        request.options.output = dir.path().join("two.mp4").to_string_lossy().into_owned();
        let other = Checkpoints::open(&request).unwrap();
        for ext in ["png", "crc"] {
            let origin = source.frame_path(0).with_extension(ext);
            std::fs::copy(&origin, source.frame_path(1).with_extension(ext)).unwrap();
            std::fs::copy(&origin, other.frame_path(0).with_extension(ext)).unwrap();
        }
        assert_eq!(source.read(0), Some(pixels));
        assert!(source.read(1).is_none());
        assert!(other.read(0).is_none());
        let path = other.folder.join("settings.json");
        drop(other);
        let mut old: serde_json::Value =
            serde_json::from_slice(&Checkpoints::manifest(&request).unwrap()).unwrap();
        old["frame_format"] = 2.into();
        old["renderer_revision"] = 2.into();
        let bytes = serde_json::to_vec(&old).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        assert!(Checkpoints::open(&request).is_err());
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }

    #[test]
    fn restores_lossless_frames_and_checks_the_render_settings() {
        let folder = tempfile::tempdir().unwrap();
        let mut request = VideoRequest {
            options: VideoOptions {
                width: 64,
                height: 64,
                output: folder
                    .path()
                    .join("test.mp4")
                    .to_string_lossy()
                    .into_owned(),
                ..Default::default()
            },
            backend: Backend::Gpu,
            start: View::default(),
            end: View::default(),
            colours: Default::default(),
            formula: None,
            tracks: Default::default(),
        };
        let pixels = [42, 3, 18, 255].repeat(64 * 64);
        // Simulate a previous manifest which serialised inactive gradient stops.
        let path = folder.path().join("test.mp4.frames");
        std::fs::create_dir(&path).unwrap();
        let mut legacy: serde_json::Value =
            serde_json::from_slice(&Checkpoints::manifest(&request).unwrap()).unwrap();
        legacy["colours"]["custom"] = serde_json::json!([[1, 2, 3], [4, 5, 6]]);
        let bytes = serde_json::to_vec(&legacy).unwrap();
        std::fs::write(path.join("settings.json"), &bytes).unwrap();
        let checkpoints = Checkpoints::open(&request).unwrap();
        assert_eq!(checkpoints.settings_crc, crc32fast::hash(&bytes));
        checkpoints.write(0, &pixels).unwrap();
        assert!(Checkpoints::open(&request).is_err());
        drop(checkpoints);

        request.options.encoder = Encoder::Nvidia;
        let checkpoints = Checkpoints::open(&request).unwrap();
        assert_eq!(checkpoints.read(0), Some(pixels));
        image::save_buffer(
            checkpoints.frame_path(0),
            &[1, 2, 3, 255].repeat(64 * 64),
            64,
            64,
            image::ColorType::Rgba8,
        )
        .unwrap();
        assert!(checkpoints.read(0).is_none());
        assert!(checkpoints.read(1).is_none());
        drop(checkpoints);
        request.start.zoom = 0.25;
        assert!(Checkpoints::open(&request).is_err());
    }
}
