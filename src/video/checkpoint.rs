use super::VideoRequest;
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
        serde_json::to_vec(&serde_json::json!({
            "frame_format": 3,
            "renderer_revision": 4,
            "backend": request.backend,
            "start": SavedView::from(&request.start),
            "end": SavedView::from(&request.end),
            "formula": request.formula.as_ref().map(|formula| formula.fingerprint()),
            "tracks": request.tracks,
            "colours": request.colours,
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
            if len != manifest.len() as u64
                || std::fs::read(&path).map_err(|e| e.to_string())? != manifest
            {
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
        let folder = PathBuf::from(format!("{}.frames", request.options.output.trim()));
        Self::compatible(&folder, &Self::manifest(request)?)
    }

    pub(super) fn scan(
        request: &VideoRequest,
        control: &super::VideoControl,
    ) -> Result<String, String> {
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
        Ok(format!(
            "Compatible · {usable} verified · {missing} missing · {corrupt} corrupt · {} of {count} to render",
            missing + corrupt
        ))
    }

    pub fn open(request: &VideoRequest) -> Result<Self, String> {
        let options = &request.options;
        let output = Path::new(options.output.trim());
        let name = output
            .file_name()
            .ok_or("Invalid output filename.")?
            .to_string_lossy();
        let folder = output.with_file_name(format!("{name}.frames"));
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("Cannot create the checkpoint folder: {error}"))?;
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
        let validate = |mut snapshot: crate::project::Project| -> Result<(), String> {
            let request = snapshot.checkpoint_request()?;
            if !snapshot.video.checkpoints
                || !Self::compatible(&self.folder, &Self::manifest(&request)?)?
            {
                return Err("Resume file does not match these frames. Choose a new name.".into());
            }
            Ok(())
        };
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
        let checkpoints = Checkpoints::open(&request).unwrap();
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
