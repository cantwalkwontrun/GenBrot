use crate::fixed::Fixed;
use crate::formula::{
    ESCAPE_RADIUS, FormulaSettings, MAX_EXPRESSION_BYTES, MAX_FORMULA_ZOOM, PARAMETER_LIMIT,
};
use crate::fractal::{Backend, MAX_ZOOM, View};
use crate::presets::{self, UserPreset};
use crate::timeline::{Position, Tracks};
use crate::video::VideoOptions;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const VERSION: u32 = 2;
const MAX_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedView {
    real: String,
    imaginary: String,
    zoom: f64,
}

impl From<&View> for SavedView {
    fn from(view: &View) -> Self {
        Self {
            real: view.re.storage_decimal(),
            imaginary: view.im.storage_decimal(),
            zoom: view.zoom,
        }
    }
}

impl SavedView {
    pub fn view(&self) -> Result<View, String> {
        let view = View {
            lens: Default::default(),
            re: Fixed::parse(&self.real)?,
            im: Fixed::parse(&self.imaginary)?,
            zoom: self.zoom,
        };
        if !(0.0..=MAX_ZOOM).contains(&view.zoom)
            || view.re.to_f64().abs() >= 1_000_000.0
            || view.im.to_f64().abs() >= 1_000_000.0
        {
            return Err("Project contains a camera position outside the supported range.".into());
        }
        Ok(view)
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub(crate) version: u32,
    pub scene: UserPreset,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coordinate_draft: Option<[String; 2]>,
    // Undo-only state. Treat drafts from disk conservatively.
    #[serde(skip)]
    pub draft_conflict: Option<bool>,
    #[serde(skip)]
    pub pan_links: Option<[bool; 2]>,
    #[serde(skip)]
    pub pan_centre: Option<(Fixed, Fixed)>,
    #[serde(skip)]
    pub inactive: std::collections::VecDeque<crate::formula::Parameter>,
    pub formula_draft: FormulaSettings,
    pub custom_formula: bool,
    pub tracks: Tracks,
    pub playhead: Position,
    // Reverse passes and later cycles can display the same source keyframe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat_frame: Option<u32>,
    #[serde(default)]
    pub timeline_open: bool,
    #[serde(default)]
    pub timeline_preview: bool,
    pub backend: Backend,
    pub animate_colours: bool,
    pub camera_start: Option<SavedView>,
    pub camera_end: Option<SavedView>,
    pub video: VideoOptions,
    pub video_follow_live: bool,
}

impl Project {
    pub fn new(scene: UserPreset, formula_draft: FormulaSettings, video: VideoOptions) -> Self {
        Self {
            version: VERSION,
            scene,
            coordinate_draft: None,
            draft_conflict: None,
            pan_links: None,
            pan_centre: None,
            inactive: Default::default(),
            formula_draft,
            custom_formula: false,
            tracks: Tracks::default(),
            playhead: Position::START,
            repeat_frame: None,
            timeline_open: false,
            timeline_preview: false,
            backend: Backend::Cpu,
            animate_colours: false,
            camera_start: None,
            camera_end: None,
            video,
            video_follow_live: true,
        }
    }

    pub fn checkpoint_request(&mut self) -> Result<crate::video::VideoRequest, String> {
        let (formula, tracks) = if self.custom_formula {
            let program = self.formula_draft.compile()?;
            (
                Some(self.formula_draft.snapshot(&program)),
                self.tracks.active(&self.formula_draft.parameters),
            )
        } else {
            (None, Tracks::default())
        };
        Ok(crate::video::VideoRequest {
            options: self.video.clone(),
            start: self
                .camera_start
                .as_ref()
                .ok_or("Missing checkpoint start.")?
                .view()?,
            end: self
                .camera_end
                .as_ref()
                .ok_or("Missing checkpoint end.")?
                .view()?,
            backend: self.backend,
            colours: self.scene.colours.clone(),
            formula,
            tracks,
        })
    }

    fn validate(&self) -> Result<(), String> {
        if !(1..=VERSION).contains(&self.version) {
            return Err(format!(
                "Project format version {} is unsupported.",
                self.version
            ));
        }
        self.scene.view()?;
        if self
            .coordinate_draft
            .as_ref()
            .is_some_and(|pair| pair.iter().any(|text| text.chars().count() > 450))
        {
            return Err("Coordinate draft is too long.".into());
        }
        for camera in [&self.camera_start, &self.camera_end].into_iter().flatten() {
            camera.view()?;
        }
        if self.custom_formula && self.scene.zoom > MAX_FORMULA_ZOOM {
            return Err("Custom formula zoom is outside the supported range.".into());
        }
        let draft = &self.formula_draft;
        if draft.seed.chars().count() > MAX_EXPRESSION_BYTES
            || draft.recurrence.chars().count() > MAX_EXPRESSION_BYTES
            || !ESCAPE_RADIUS.contains(&draft.escape_radius)
            || draft.parameters.len() > 8
            || draft.parameters.iter().any(|parameter| {
                parameter.name.len() > 24
                    || !(-PARAMETER_LIMIT..=PARAMETER_LIMIT).contains(&parameter.min)
                    || !(-PARAMETER_LIMIT..=PARAMETER_LIMIT).contains(&parameter.max)
                    || parameter.min >= parameter.max
                    || !(parameter.min..=parameter.max).contains(&parameter.value)
            })
        {
            return Err("Project contains invalid formula settings.".into());
        }
        self.tracks.validate_structure()?;
        if self.playhead > Position::END {
            return Err("Project contains an invalid playhead position.".into());
        }
        self.video.validate_settings()?;
        Ok(())
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        Self::read_version(path).map(|(project, _)| project)
    }

    pub fn read_version(path: &Path) -> Result<(Self, Vec<u8>), String> {
        let data = read_bytes(path)?;
        Ok((Self::decode(&data)?, data))
    }

    fn decode(data: &[u8]) -> Result<Self, String> {
        let project: Self = serde_json::from_slice(data).map_err(|error| error.to_string())?;
        project.validate()?;
        Ok(project)
    }

    fn encode(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let mut upgraded = self.clone();
        upgraded.version = VERSION;
        serde_json::to_vec_pretty(&upgraded).map_err(|error| error.to_string())
    }

    // Internal checkpoint writer. Interactive saves must go through save_checked.
    pub fn write(&self, path: &Path) -> Result<(), String> {
        write_atomic(path, &self.encode()?)
    }

    pub fn save_checked(&self, path: &Path, expected: Option<&[u8]>) -> Result<Vec<u8>, String> {
        if is_checkpoint(path) {
            return Err(
                "This file belongs to a video export. Use Save As outside the frames folder."
                    .into(),
            );
        }
        let data = self.encode()?;
        // Keep the lock separate from the file being atomically replaced.
        let name = path
            .file_name()
            .ok_or("Invalid project filename")?
            .to_string_lossy();
        let units = if cfg!(windows) {
            name.encode_utf16().count()
        } else {
            name.len()
        };
        let lock_path = if units > 250 {
            let id = crc32fast::hash(name.to_uppercase().as_bytes());
            path.with_file_name(format!(".genbrot-{id:08x}.lock"))
        } else {
            let mut lock = path.as_os_str().to_owned();
            lock.push(".lock");
            PathBuf::from(lock)
        };
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(lock_path)
            .map_err(|e| e.to_string())?;
        lock.try_lock()
            .map_err(|_| "Another window is saving this file. Try again.")?;
        if let Some(original) = expected
            && read_bytes(path).as_deref() != Ok(original)
        {
            return Err("The project changed on disk or is unavailable. Use Save As to keep your edits in another file.".into());
        }
        write_atomic(path, &data)?;
        Ok(data)
    }
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut data))
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > MAX_BYTES {
        return Err("Project file is larger than 16 MiB.".into());
    }
    Ok(data)
}

pub fn is_checkpoint(path: &Path) -> bool {
    let reserved = |p: &Path| {
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        let name = name.trim_end_matches(['.', ' ']);
        let frames = p
            .parent()
            .and_then(Path::extension)
            .is_some_and(|ext| ext.eq_ignore_ascii_case("frames"));
        let name = name.to_ascii_lowercase();
        frames
            && (matches!(
                name.as_str(),
                "resume.mandelbrot" | "settings.json" | "render.lock"
            ) || (name.starts_with("frame-")
                && (name.ends_with(".png") || name.ends_with(".crc")))
                || (name.starts_with("resume-original-") && name.ends_with(".bak")))
    };
    reserved(path)
        || path.canonicalize().is_ok_and(|p| reserved(&p))
        || path
            .parent()
            .zip(path.file_name())
            .is_some_and(|(parent, name)| {
                parent.canonicalize().is_ok_and(|p| reserved(&p.join(name)))
            })
}

pub fn recovery_path() -> Option<PathBuf> {
    Some(
        presets::preset_path()?
            .parent()?
            .join("recovery.mandelbrot"),
    )
}

pub fn write_recovery(path: &Path, data: &[u8]) -> Result<(), String> {
    // Check the exact bytes the recovery reader would load before replacing a good backup.
    Project::decode(data)?;
    write_atomic(path, data)
}

pub(crate) fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    if data.len() as u64 > MAX_BYTES {
        return Err("Project file would exceed 16 MiB.".into());
    }
    let parent = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    // tempfile uses MoveFileExW for publication. Resolve the existing
    // directory to Windows' extended path form before adding the new name.
    #[cfg(windows)]
    let absolute = parent.canonicalize().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    let parent = absolute.as_path();
    #[cfg(windows)]
    let path = parent.join(path.file_name().ok_or("Missing project filename")?);
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
    file.write_all(data).map_err(|error| error.to_string())?;
    file.as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    file.persist(path)
        .map_err(|error| error.error.to_string())?;
    Ok(())
}
