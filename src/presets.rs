use crate::fixed::Fixed;
use crate::formula::{FormulaSettings, MAX_FORMULA_ZOOM};
use crate::fractal::{ColourSettings, MAX_ZOOM, View};
use crate::timeline::SavedTimeline;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

const MAX_PRESET_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraMove {
    #[serde(default)]
    pub colour_speed: Option<f32>,
    pub start: Option<crate::project::SavedView>,
    pub end: Option<crate::project::SavedView>,
    pub zoom_change: f64,
    pub smooth: bool,
    pub focal: bool,
    pub ping_pong: bool,
    pub repeats: u32,
    pub blend: u32,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct UserPreset {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_move: Option<CameraMove>,
    pub name: String,
    pub real: String,
    pub imaginary: String,
    pub zoom: f64,
    pub iterations: u32,
    pub samples: usize,
    pub quality: f32,
    pub colours: ColourSettings,
    pub animation_speed: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<FormulaSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<SavedTimeline>,
}

impl UserPreset {
    pub fn view(&self) -> Result<View, String> {
        if self.name.trim().is_empty()
            || self.name.chars().count() > 80
            || !self.zoom.is_finite()
            || !(0.0..=MAX_ZOOM).contains(&self.zoom)
            || !(32..=500_000).contains(&self.iterations)
            || !(1..=8).contains(&self.samples)
            || !(0.25..=2.0).contains(&self.quality)
            || !self.colours.camera.valid()
            || !self.colours.effects.valid()
            || !(0.0..=1.0).contains(&self.colours.phase)
            || !(0.1..=4.0).contains(&self.colours.density)
            || !(0.0..=2.0).contains(&self.colours.brightness)
            || !(0.0..=0.5).contains(&self.animation_speed)
            || !(2..=8).contains(&self.colours.custom.len())
        {
            return Err("Preset contains invalid settings.".into());
        }
        if let Some(m) = &self.camera_move {
            if m.colour_speed.is_some_and(|v| !(-1.0..=1.0).contains(&v)) {
                return Err("Invalid palette speed".into());
            }
            let t = self
                .timeline
                .as_ref()
                .ok_or("Camera move needs timing")?
                .timing();
            if !t.is_valid()
                || !(-200.0..=200.).contains(&m.zoom_change)
                || !(1..=crate::timeline::MAX_REPEATS).contains(&m.repeats)
                || m.blend > t.last_frame()
            {
                return Err("Invalid preset camera move".into());
            }
            for v in m.start.iter().chain(&m.end) {
                if v.view()?.zoom > MAX_FORMULA_ZOOM && self.formula.is_some() {
                    return Err("Camera capture exceeds custom formula limit".into());
                }
            }
        }
        if let Some(mut formula) = self.formula.clone() {
            if self.zoom > MAX_FORMULA_ZOOM {
                return Err("A custom formula preset exceeds the zoom limit.".into());
            }
            formula
                .compile()
                .map_err(|error| format!("{}: {error}", self.name))?;
            if let Some(timeline) = &self.timeline {
                if !timeline.timing().is_valid() {
                    return Err(
                        "Preset contains an invalid timeline duration or frame rate.".into(),
                    );
                }
                timeline.tracks.validate(&formula.parameters)?;
            }
        } else if let Some(t) = &self.timeline
            && (!t.tracks.is_empty() || !t.timing().is_valid())
        {
            return Err("Invalid preset timing or formula tracks without a formula.".into());
        }
        let re = Fixed::parse(&self.real).map_err(str::to_owned)?;
        let im = Fixed::parse(&self.imaginary).map_err(str::to_owned)?;
        if re.to_f64().abs() >= 1_000_000.0 || im.to_f64().abs() >= 1_000_000.0 {
            return Err("Preset coordinates are outside the supported range.".into());
        }
        Ok(View {
            lens: Default::default(),
            re,
            im,
            zoom: self.zoom,
        })
    }
}

pub fn preset_path() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
    }
    .map(|p| p.join("Mandelbrot Studio").join("presets-v2.json"))
}

pub fn load(path: &Path) -> Result<Vec<UserPreset>, String> {
    // Bootstrap the new library once from the legacy location. The first edit
    // writes only to the versioned file, so old releases cannot strip new fields.
    if !path.try_exists().map_err(|e| e.to_string())? {
        if path
            .file_name()
            .is_some_and(|name| name == "presets-v2.json")
        {
            return load(&path.with_file_name("presets.json"));
        }
        return Ok(Vec::new());
    }
    let metadata = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if metadata.len() > MAX_PRESET_BYTES {
        return Err("Preset file is larger than 64 MiB.".into());
    }
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let presets: Vec<UserPreset> = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
    if presets.len() > 100 {
        return Err("Preset file has more than 100 presets.".into());
    }
    for preset in &presets {
        preset.view()?;
    }
    Ok(presets)
}

pub enum Change<'a> {
    Add(&'a UserPreset),
    Delete(&'a UserPreset),
}

pub fn change(path: &Path, change: Change<'_>) -> Result<Vec<UserPreset>, String> {
    let parent = path.parent().ok_or("Invalid preset folder.")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.with_extension("lock"))
        .map_err(|e| e.to_string())?;
    lock.try_lock()
        .map_err(|_| "Another window is saving presets. Try again.")?;
    let mut items = load(path)?;
    match change {
        Change::Add(preset) => {
            if items
                .iter()
                .any(|item| item.name.eq_ignore_ascii_case(&preset.name))
            {
                return Err("That preset name is already in use. Choose a new name.".into());
            }
            items.push(preset.clone());
        }
        Change::Delete(preset) => {
            let index = items
                .iter()
                .position(|item| item.name == preset.name)
                .ok_or("Another window removed this preset.")?;
            if serde_json::to_vec(&items[index]).map_err(|e| e.to_string())?
                != serde_json::to_vec(preset).map_err(|e| e.to_string())?
            {
                return Err("Another window updated the preset. Reopen it before deleting.".into());
            }
            items.remove(index);
        }
    }
    save(path, &items)?;
    Ok(items)
}

fn save(path: &Path, presets: &[UserPreset]) -> Result<(), String> {
    if presets.len() > 100 {
        return Err("At most 100 presets can be saved.".into());
    }
    for preset in presets {
        preset.view()?;
    }
    let parent = path.parent().ok_or("Invalid preset path.")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(&mut temporary, presets).map_err(|e| e.to_string())?;
    temporary.write_all(b"\n").map_err(|e| e.to_string())?;
    if temporary
        .as_file()
        .metadata()
        .map_err(|e| e.to_string())?
        .len()
        > MAX_PRESET_BYTES
    {
        return Err("Preset file would be larger than 64 MiB.".into());
    }
    temporary.as_file().sync_all().map_err(|e| e.to_string())?;
    temporary.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saves_and_replaces_named_presets_without_losing_precision() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("presets-v2.json");
        let colours = ColourSettings {
            palette: crate::fractal::Palette::Custom,
            custom: vec![[3, 4, 5], [240, 20, 100]],
            ..Default::default()
        };
        let preset = UserPreset {
            camera_move: None,
            name: "Deep view".into(),
            real: "-1.00000000000000000000000000000000000000000000000000000000000000001".into(),
            imaginary: "0".into(),
            zoom: 60.0,
            iterations: 2000,
            samples: 1,
            quality: 0.8,
            colours,
            animation_speed: 0.04,
            formula: None,
            timeline: None,
        };
        let mut custom = preset.clone();
        custom.name = "Julia view".into();
        custom.zoom = 0.5;
        let mut formula = crate::formula::JULIA.settings();
        formula.parameters[0].min = -0.8;
        formula.parameters[0].value = -0.72;
        custom.formula = Some(formula);
        let mut tracks = crate::timeline::Tracks::default();
        tracks
            .set_key("a", crate::timeline::Position::START, -0.72)
            .unwrap();
        tracks
            .set_key("a", crate::timeline::Position::END, -0.3)
            .unwrap();
        tracks.set_interpolation("a", crate::timeline::Interpolation::Hold);
        custom.timeline = Some(SavedTimeline {
            fps: 24,
            seconds: 5.0,
            tracks,
        });
        save(&path, &[preset.clone(), custom]).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded[0].view().unwrap().re, preset.view().unwrap().re);
        assert_eq!(loaded[0].colours.palette, crate::fractal::Palette::Custom);
        assert_eq!(loaded[0].colours.custom, preset.colours.custom);
        assert!(loaded[0].formula.is_none());
        assert!(loaded[0].timeline.is_none());
        let formula = loaded[1].formula.as_ref().unwrap();
        assert_eq!(formula.recurrence, "z^2 + complex(a, b)");
        assert_eq!(formula.parameters[0].value, -0.72);
        assert_eq!(formula.parameters[0].min, -0.8);
        let timeline = loaded[1].timeline.as_ref().unwrap();
        assert_eq!(timeline.timing().frames(), 120);
        let track = timeline.tracks.track("a").unwrap();
        assert_eq!(track.interpolation, crate::timeline::Interpolation::Hold);
        assert_eq!(track.sample(crate::timeline::Position::END), Some(-0.3));
        let mut third = preset.clone();
        third.name = "Third".into();
        change(&path, Change::Add(&third)).unwrap();
        assert!(change(&path, Change::Add(&third)).is_err());
        let mut stale = preset.clone();
        stale.iterations += 1;
        assert!(change(&path, Change::Delete(&stale)).is_err());
        let merged = change(&path, Change::Delete(&preset)).unwrap();
        assert_eq!(merged[1].name, "Third");
        save(&path, &[]).unwrap();
        assert!(load(&path).unwrap().is_empty());
    }
}
