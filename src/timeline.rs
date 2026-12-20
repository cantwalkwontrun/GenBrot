use crate::formula::{Formula, PARAMETER_LIMIT, Parameter};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_FPS: u32 = 120;
pub const MAX_SECONDS: u32 = 300;
pub const MAX_REPEATS: u32 = 20;
const MAX_KEYS_PER_TRACK: usize = 512;
const TICKS: u32 = 1_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Position(u32);

impl Position {
    pub const START: Self = Self(0);
    pub const END: Self = Self(TICKS);

    pub fn from_fraction(fraction: f64) -> Self {
        Self((fraction.clamp(0.0, 1.0) * f64::from(TICKS)).round() as u32)
    }

    pub fn fraction(self) -> f64 {
        f64::from(self.0) / f64::from(TICKS)
    }

    pub fn offset_from(self, other: Self) -> i64 {
        i64::from(self.0) - i64::from(other.0)
    }

    pub fn shifted(self, offset: i64) -> Self {
        Self((i64::from(self.0) + offset).clamp(0, i64::from(TICKS)) as u32)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Timing {
    pub fps: u32,
    pub seconds: f64,
}

/// Output time runs forwards. Keys and colour phase always follow the
/// source frame, including on a reverse pass and after a loop wraps.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Repeats {
    pub count: u32,
    pub ping_pong: bool,
}

impl Default for Repeats {
    fn default() -> Self {
        Self {
            count: 1,
            ping_pong: false,
        }
    }
}

impl Repeats {
    pub(crate) fn cycle(self, timing: Timing) -> u32 {
        if self.ping_pong && timing.frames() > 1 {
            // Omit both duplicated turning points: A B C D C B | A B ...
            timing.last_frame().saturating_mul(2)
        } else {
            timing.frames()
        }
    }

    pub fn frames(self, timing: Timing) -> u32 {
        self.cycle(timing).saturating_mul(self.count).max(1)
    }

    pub fn source(self, timing: Timing, output: u32) -> u32 {
        let cycle = self.cycle(timing);
        let index = output % cycle;
        if index >= timing.frames() {
            cycle - index
        } else {
            index
        }
    }
}

impl Timing {
    pub fn frames(self) -> u32 {
        ((f64::from(self.fps) * self.seconds).round() as u32).max(1)
    }

    pub fn last_frame(self) -> u32 {
        self.frames() - 1
    }

    pub fn position(self, frame: u32) -> Position {
        if self.last_frame() == 0 {
            return Position::START;
        }
        Position::from_fraction(f64::from(frame) / f64::from(self.last_frame()))
    }

    pub fn frame(self, position: Position) -> u32 {
        (position.fraction() * f64::from(self.last_frame())).round() as u32
    }

    pub fn shifted_position(self, position: Position, frames: i64) -> Position {
        if frames == 0 {
            return position;
        }
        self.position(
            (i64::from(self.frame(position)) + frames).clamp(0, i64::from(self.last_frame()))
                as u32,
        )
    }

    pub fn seconds_at(self, position: Position) -> f64 {
        position.fraction() * f64::from(self.last_frame()) / f64::from(self.fps.max(1))
    }

    pub fn is_valid(self) -> bool {
        (1..=MAX_FPS).contains(&self.fps)
            && self.seconds > 0.0
            && self.seconds <= f64::from(MAX_SECONDS)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Interpolation {
    #[default]
    Linear,
    Smooth,
    Hold,
}

impl Interpolation {
    pub const ALL: [Self; 3] = [Self::Linear, Self::Smooth, Self::Hold];

    pub fn name(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Smooth => "Ease in/out",
            Self::Hold => "Hold",
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Self::Linear => "Changes at a constant rate between keys.",
            Self::Smooth => "Slows down near each key and speeds up between them.",
            Self::Hold => "Keeps the old value until the next key.",
        }
    }

    pub fn apply(self, t: f64) -> f64 {
        match self {
            Self::Linear => t,
            Self::Smooth => t * t * (3.0 - 2.0 * t),
            Self::Hold => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    pub position: Position,
    pub value: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub easing: Option<Interpolation>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct KeyRef {
    pub name: String,
    pub position: Position,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub name: String,
    pub interpolation: Interpolation,
    keys: Vec<Keyframe>,
}

impl Track {
    pub fn keys(&self) -> &[Keyframe] {
        &self.keys
    }

    pub fn key_at(&self, position: Position) -> Option<Keyframe> {
        self.key_index(position).ok().map(|index| self.keys[index])
    }

    fn key_index(&self, position: Position) -> Result<usize, usize> {
        self.keys
            .binary_search_by_key(&position, |key| key.position)
    }

    pub fn sample(&self, position: Position) -> Option<f64> {
        let first = self.keys.first()?;
        match self.key_index(position) {
            Ok(index) => Some(self.keys[index].value),
            Err(0) => Some(first.value),
            Err(index) if index == self.keys.len() => self.keys.last().map(|key| key.value),
            Err(index) => {
                let left = self.keys[index - 1];
                let right = self.keys[index];
                // A flat track must agree bit-for-bit with the geometry cache.
                if left.value.to_bits() == right.value.to_bits() {
                    return Some(left.value);
                }
                let t = f64::from(position.0 - left.position.0)
                    / f64::from(right.position.0 - left.position.0);
                let t = left.easing.unwrap_or(self.interpolation).apply(t);
                Some(left.value * (1.0 - t) + right.value * t)
            }
        }
    }

    pub fn has_collision(&self, timing: Timing) -> bool {
        self.keys
            .windows(2)
            .any(|k| timing.frame(k[0].position) == timing.frame(k[1].position))
    }
    fn varies(&self) -> bool {
        self.keys
            .windows(2)
            .any(|pair| pair[0].value.to_bits() != pair[1].value.to_bits())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Tracks(Vec<Track>);

impl Tracks {
    pub fn track(&self, name: &str) -> Option<&Track> {
        self.0.iter().find(|track| track.name == name)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|track| track.name.as_str())
    }

    pub fn remapped(
        &self,
        targets: &[Option<String>],
        parameters: &[Parameter],
    ) -> Result<Self, &'static str> {
        if targets.len() != self.0.len() {
            return Err("Tracks changed. Reopen the mapping.");
        }
        let mut tracks = Self::default();
        for (source, target) in self.0.iter().zip(targets) {
            if let Some(target) = target {
                if tracks.track(target).is_some() {
                    return Err("Choose a different destination for each track.");
                }
                let mut mapped = source.clone();
                mapped.name.clone_from(target);
                tracks.0.push(mapped);
            }
        }
        tracks.validate(parameters)?;
        Ok(tracks)
    }

    pub fn active(&self, parameters: &[Parameter]) -> Self {
        Self(
            self.0
                .iter()
                .filter(|track| {
                    parameters
                        .iter()
                        .any(|parameter| parameter.name == track.name)
                })
                .cloned()
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn varies(&self) -> bool {
        self.0.iter().any(Track::varies)
    }

    pub fn apply(&self, formula: &mut Formula, position: Position) {
        for track in &self.0 {
            if let Some(index) = formula.parameter_index(&track.name)
                && let Some(value) = track.sample(position)
            {
                formula.set_parameter(index, value);
            }
        }
    }

    pub fn set_key(
        &mut self,
        name: &str,
        position: Position,
        value: f64,
    ) -> Result<(), &'static str> {
        if position > Position::END || !(-PARAMETER_LIMIT..=PARAMETER_LIMIT).contains(&value) {
            return Err("That keyframe is outside the supported time or value range.");
        }
        let index = match self.0.iter().position(|track| track.name == name) {
            Some(index) => index,
            None => {
                self.0.push(Track {
                    name: name.to_owned(),
                    interpolation: Interpolation::default(),
                    keys: Vec::new(),
                });
                self.0.len() - 1
            }
        };
        let keys = &mut self.0[index].keys;
        match keys.binary_search_by_key(&position, |key| key.position) {
            Ok(index) => keys[index].value = value,
            Err(index) if keys.len() < MAX_KEYS_PER_TRACK => {
                keys.insert(
                    index,
                    Keyframe {
                        position,
                        value,
                        easing: None,
                    },
                );
            }
            Err(_) => return Err("This track already has 512 keys. Remove one to add another."),
        }
        Ok(())
    }

    pub fn set_interpolation(&mut self, name: &str, mode: Interpolation) {
        if let Some(track) = self.0.iter_mut().find(|track| track.name == name) {
            track.interpolation = mode;
        }
    }

    pub fn set_segment_easing(&mut self, name: &str, at: Position, easing: Option<Interpolation>) {
        if let Some(track) = self.0.iter_mut().find(|track| track.name == name)
            && let Ok(index) = track.key_index(at)
        {
            track.keys[index].easing = easing;
        }
    }

    pub fn shifted_keys(
        &self,
        selected: &BTreeSet<KeyRef>,
        timing: Timing,
        offset: i64,
    ) -> Result<Self, &'static str> {
        if offset == 0 || selected.is_empty() {
            return Ok(self.clone());
        }
        let mut result = self.clone();
        for track in &mut result.0 {
            let chosen: BTreeSet<_> = selected
                .iter()
                .filter(|key| key.name == track.name)
                .map(|key| key.position)
                .collect();
            if chosen.is_empty() {
                continue;
            }
            let mut occupied: BTreeSet<_> = track
                .keys
                .iter()
                .filter(|key| !chosen.contains(&key.position))
                .map(|key| timing.frame(key.position))
                .collect();
            for key in &mut track.keys {
                if chosen.contains(&key.position) {
                    let destination = i64::from(timing.frame(key.position)) + offset;
                    if !(0..=i64::from(timing.last_frame())).contains(&destination) {
                        return Err("The selection would move outside the timeline.");
                    }
                    if !occupied.insert(destination as u32) {
                        return Err("A key already occupies that frame on a selected track.");
                    }
                    key.position = timing.position(destination as u32);
                }
            }
            track.keys.sort_unstable_by_key(|key| key.position);
        }
        Ok(result)
    }

    pub fn move_key(
        &mut self,
        name: &str,
        from: Position,
        to: Position,
        timing: Timing,
    ) -> Result<(), &'static str> {
        if to > Position::END {
            return Err("That frame is outside this timeline.");
        }
        if from == to {
            return Ok(());
        }
        let Some(track) = self.0.iter_mut().find(|track| track.name == name) else {
            return Err("Select an existing key.");
        };
        if track
            .keys
            .iter()
            .any(|key| key.position != from && timing.frame(key.position) == timing.frame(to))
        {
            return Err("This track already has a key at that position.");
        }
        let index = track
            .key_index(from)
            .map_err(|_| "Select an existing key.")?;
        let mut key = track.keys.remove(index);
        key.position = to;
        let index = track.keys.partition_point(|other| other.position < to);
        track.keys.insert(index, key);
        Ok(())
    }

    pub fn remove_key(&mut self, name: &str, position: Position) {
        if let Some(index) = self.0.iter().position(|track| track.name == name) {
            let track = &mut self.0[index];
            if let Ok(key_index) = track.key_index(position) {
                track.keys.remove(key_index);
            }
            if track.keys.is_empty() {
                self.0.remove(index);
            }
        }
    }

    pub fn validate(&self, parameters: &[Parameter]) -> Result<(), &'static str> {
        self.validate_structure()?;
        if self.0.iter().any(|track| {
            !parameters
                .iter()
                .any(|parameter| parameter.name == track.name)
        }) {
            return Err("Preset contains an unknown formula parameter.");
        }
        Ok(())
    }

    pub fn validate_structure(&self) -> Result<(), &'static str> {
        for (index, track) in self.0.iter().enumerate() {
            if track.name.is_empty()
                || track.name.len() > 24
                || self.0[..index].iter().any(|other| other.name == track.name)
                || track.keys.is_empty()
                || track.keys.len() > MAX_KEYS_PER_TRACK
                || track.keys.iter().any(|key| {
                    key.position > Position::END
                        || !(-PARAMETER_LIMIT..=PARAMETER_LIMIT).contains(&key.value)
                })
                || track
                    .keys
                    .windows(2)
                    .any(|pair| pair[0].position >= pair[1].position)
            {
                return Err("Preset contains invalid formula keyframes.");
            }
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedTimeline {
    pub fps: u32,
    pub seconds: f64,
    pub tracks: Tracks,
}

impl SavedTimeline {
    pub fn timing(&self) -> Timing {
        Timing {
            fps: self.fps,
            seconds: self.seconds,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_animate_independently_by_name_and_use_the_middle_key() {
        let mut settings = crate::formula::JULIA.settings();
        // Put b first in the program to catch accidental index-based binding.
        settings.recurrence = "z^2 + complex(b, a)".into();
        let program = settings.compile().unwrap();
        let mut tracks = Tracks::default();
        let middle = Position::from_fraction(0.5);
        tracks.set_key("a", Position::START, 0.0).unwrap();
        tracks.set_key("a", middle, 1.0).unwrap();
        tracks.set_key("a", Position::END, 0.0).unwrap();
        tracks.set_key("b", Position::START, -1.0).unwrap();
        tracks.set_key("b", Position::END, 1.0).unwrap();
        tracks.set_interpolation("a", Interpolation::Smooth);
        tracks.set_interpolation("b", Interpolation::Hold);

        let mut formula = settings.snapshot(&program);
        let a = formula.parameter_index("a").unwrap();
        let b = formula.parameter_index("b").unwrap();
        tracks.apply(&mut formula, Position::from_fraction(0.125));
        assert_eq!(formula.parameter(a), Some(0.15625));
        assert_eq!(formula.parameter(b), Some(-1.0));
        tracks.apply(&mut formula, middle);
        assert_eq!(formula.parameter(a), Some(1.0));
        tracks.apply(&mut formula, Position::END);
        assert_eq!(formula.parameter(a), Some(0.0));
        assert_eq!(formula.parameter(b), Some(1.0));
    }

    #[test]
    fn retiming_a_key_preserves_both_values_on_a_collision() {
        let timing = Timing {
            fps: 11,
            seconds: 1.0,
        };
        let mut tracks = Tracks::default();
        tracks.set_key("a", Position::START, 0.0).unwrap();
        tracks.set_key("a", Position::END, 1.0).unwrap();
        assert!(
            tracks
                .move_key("a", Position::START, Position::END, timing)
                .is_err()
        );
        let at = Position::from_fraction(0.4);
        tracks.move_key("a", Position::END, at, timing).unwrap();
        let track = tracks.track("a").unwrap();
        assert_eq!(track.keys().len(), 2);
        assert_eq!(track.key_at(at).map(|key| key.value), Some(1.0));
        assert_eq!(track.sample(Position::END), Some(1.0));
    }

    #[test]
    fn a_segment_override_follows_its_key_without_overwriting_another_key() {
        let mut tracks = Tracks::default();
        let middle = Position::from_fraction(0.5);
        tracks.set_key("a", Position::START, 0.0).unwrap();
        tracks.set_key("a", middle, 1.0).unwrap();
        tracks.set_key("a", Position::END, 2.0).unwrap();
        tracks.set_segment_easing("a", middle, Some(Interpolation::Hold));
        let sample = |position| {
            tracks
                .track("a")
                .unwrap()
                .sample(Position::from_fraction(position))
        };
        assert_eq!(sample(0.25), Some(0.5));
        assert_eq!(sample(0.75), Some(1.0));
        assert_eq!(sample(1.0), Some(2.0));

        let selected = BTreeSet::from([KeyRef {
            name: "a".into(),
            position: middle,
        }]);
        assert!(
            tracks
                .shifted_keys(
                    &selected,
                    Timing {
                        fps: 11,
                        seconds: 1.0
                    },
                    5
                )
                .is_err()
        );
        let destination = Position::from_fraction(0.4);
        let moved = tracks
            .shifted_keys(
                &selected,
                Timing {
                    fps: 11,
                    seconds: 1.0,
                },
                -1,
            )
            .unwrap();
        assert_eq!(
            moved
                .track("a")
                .unwrap()
                .key_at(destination)
                .unwrap()
                .easing,
            Some(Interpolation::Hold)
        );
    }

    #[test]
    fn group_drag_snaps_each_hold_key_to_the_export_frame() {
        let t = Timing {
            fps: 30,
            seconds: 1.0,
        };
        let mut tracks = Tracks::default();
        tracks.set_key("a", t.position(0), 0.).unwrap();
        tracks.set_key("b", t.position(0), 0.).unwrap();
        tracks.set_key("b", t.position(2), 1.).unwrap();
        tracks.set_interpolation("b", Interpolation::Hold);
        let keys = BTreeSet::from([
            KeyRef {
                name: "a".into(),
                position: t.position(0),
            },
            KeyRef {
                name: "b".into(),
                position: t.position(2),
            },
        ]);
        let moved = tracks.shifted_keys(&keys, t, 1).unwrap();
        assert_eq!(moved.track("b").unwrap().sample(t.position(3)), Some(1.0));
    }

    #[test]
    fn repeated_timing_never_duplicates_turning_points() {
        let timing = Timing {
            fps: 4,
            seconds: 1.0,
        };
        let sequence = |timing, ping_pong| {
            let loops = Repeats {
                count: 2,
                ping_pong,
            };
            (0..loops.frames(timing))
                .map(|frame| loops.source(timing, frame))
                .collect::<Vec<_>>()
        };
        assert_eq!(sequence(timing, false), [0, 1, 2, 3, 0, 1, 2, 3]);
        assert_eq!(sequence(timing, true), [0, 1, 2, 3, 2, 1, 0, 1, 2, 3, 2, 1]);
        assert_eq!(
            sequence(
                Timing {
                    fps: 1,
                    seconds: 1.0
                },
                true
            ),
            [0, 0]
        );
        assert_eq!(
            sequence(
                Timing {
                    fps: 2,
                    seconds: 1.0
                },
                true
            ),
            [0, 1, 0, 1]
        );
    }

    #[test]
    fn exported_frames_map_back_to_the_same_scrub_positions() {
        let timing = Timing {
            fps: MAX_FPS,
            seconds: f64::from(MAX_SECONDS),
        };
        assert_eq!(timing.position(0), Position::START);
        assert_eq!(timing.position(timing.last_frame()), Position::END);
        assert!((0..timing.frames()).all(|frame| timing.frame(timing.position(frame)) == frame));
    }
}

#[test]
fn collision_warning_changes_with_frame_rate() {
    let mut tracks = Tracks::default();
    tracks.set_key("a", Position::START, 0.).unwrap();
    tracks
        .set_key("a", Position::from_fraction(0.1), 1.)
        .unwrap();
    let t = tracks.track("a").unwrap();
    assert!(t.has_collision(Timing {
        seconds: 1.,
        fps: 4
    }));
    assert!(!t.has_collision(Timing {
        seconds: 1.,
        fps: 30
    }));
}
