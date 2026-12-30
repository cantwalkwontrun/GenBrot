use crate::project::{self, Project};
use crate::timeline::Position;
use eframe::egui;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub(super) struct ProjectFiles {
    pub path: Option<PathBuf>,
    pub status: String,
    pub recovery: Option<PathBuf>,
    pub autosave_error: Option<String>,
    disk_version: Option<Vec<u8>>,
    saved: Option<Project>,
    observed: Option<Project>,
    due: Option<Instant>,
    playhead: Position,
    repeat_frame: Option<u32>,
}

impl Default for ProjectFiles {
    fn default() -> Self {
        Self {
            path: None,
            status: String::new(),
            recovery: if cfg!(test) { None } else { new_recovery(None) },
            observed: None,
            disk_version: None,
            saved: None,
            autosave_error: None,
            due: None,
            playhead: Position::START,
            repeat_frame: None,
        }
    }
}

// Compare the owned frame snapshot without serialising on every repaint.
// These session-only fields are skipped by the project serialiser.
fn recovery_snapshot(mut snapshot: Project) -> Project {
    snapshot.draft_conflict = None;
    snapshot.pan_links = None;
    snapshot.pan_centre = None;
    snapshot.inactive.clear();
    snapshot.video.ffmpeg.clear();
    snapshot.video.draft_content = None;
    snapshot.video.source_timing = None;
    snapshot.scene.colours.effects.frame = 0;
    snapshot
}

impl ProjectFiles {
    pub fn begin(&mut self, file: Option<(PathBuf, Vec<u8>)>, snapshot: &Project, recovered: bool) {
        let (path, version) = file.unzip();
        self.disk_version = version;
        self.playhead = snapshot.playhead;
        self.repeat_frame = snapshot.repeat_frame;
        self.due = None;
        self.autosave_error = None;
        self.observed = Some(recovery_snapshot(snapshot.clone()));
        self.saved = (!recovered).then(|| snapshot.clone());
        if self.recovery.is_some() {
            self.recovery = new_recovery(path.as_deref());
        }
        self.path = path;
    }

    pub fn save(&mut self, path: PathBuf, snapshot: &Project) -> Result<(), String> {
        let same_file = self.path.as_ref().is_some_and(|original| {
            original == &path
                || original
                    .canonicalize()
                    .is_ok_and(|a| path.canonicalize().is_ok_and(|b| a == b))
        });
        let expected = if same_file {
            self.disk_version.as_deref()
        } else {
            None
        };
        let bytes = snapshot.save_checked(&path, expected)?;
        self.begin(Some((path, bytes)), snapshot, false);
        Ok(())
    }

    pub fn is_dirty(&self, snapshot: &Project) -> bool {
        let Some(saved) = &self.saved else {
            return true;
        };
        let mut content = snapshot.clone();
        content.inactive.clone_from(&saved.inactive);
        content.timeline_open = saved.timeline_open;
        content.timeline_preview = saved.timeline_preview;
        content.playhead = saved.playhead;
        content.repeat_frame = saved.repeat_frame;
        content.video.ffmpeg.clone_from(&saved.video.ffmpeg);
        content != *saved
    }

    pub fn observe(&mut self, mut snapshot: Project, moving: bool, context: &egui::Context) {
        if self.recovery.is_none() {
            return;
        }
        if moving {
            snapshot.playhead = self.playhead;
            snapshot.repeat_frame = self.repeat_frame;
        } else {
            self.playhead = snapshot.playhead;
            self.repeat_frame = snapshot.repeat_frame;
        }
        let snapshot = recovery_snapshot(snapshot);
        if self.observed.as_ref() != Some(&snapshot) {
            if self.observed.is_some() {
                self.due
                    .get_or_insert(Instant::now() + Duration::from_millis(850));
            }
            self.observed = Some(snapshot);
        }
        if let Some(due) = self.due {
            let remaining = due.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.flush();
                if self.due.is_some() {
                    context.request_repaint_after(Duration::from_secs(3));
                }
            } else {
                context.request_repaint_after(remaining);
            }
        }
    }

    pub fn flush(&mut self) {
        if self.due.is_none() {
            return;
        }
        if let (Some(path), Some(snapshot)) = (&self.recovery, &self.observed) {
            let result = serde_json::to_vec(snapshot)
                .map_err(|error| error.to_string())
                .and_then(|data| project::write_recovery(path, &data));
            match result {
                Ok(()) => {
                    self.due = None;
                    self.autosave_error = None;
                }
                Err(error) => {
                    self.autosave_error =
                        Some(format!("Autosave failed. Retrying in 3 seconds. {error}"));
                    self.due = Some(Instant::now() + Duration::from_secs(3));
                }
            }
        }
    }
}

fn new_recovery(path: Option<&std::path::Path>) -> Option<PathBuf> {
    let root = project::recovery_path()?;
    let name = path
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled");
    let name: String = name.chars().take(45).collect();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(
        root.with_file_name("Recovery")
            .join(format!("{name}-{stamp}-{}.mandelbrot", std::process::id())),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_frames_still_flush_the_latest_edit_at_the_original_deadline() {
        let mut project: Project =
            serde_json::from_str(include_str!("../../examples/Twilight.mandelbrot")).unwrap();
        let mut files = ProjectFiles::default();
        files.begin(None, &project, false);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("autosave.mandelbrot");
        files.recovery = Some(path.clone());
        let ctx = egui::Context::default();
        project.video.ffmpeg = "local.exe".into();
        project.scene.colours.effects.frame += 1;
        project.pan_links = Some([true, false]);
        files.observe(project.clone(), false, &ctx);
        assert!(files.due.is_none());
        project.scene.name = "First".into();
        files.observe(project.clone(), false, &ctx);
        let deadline = files.due.unwrap();
        project.scene.name = "Latest".into();
        files.observe(project.clone(), false, &ctx);
        assert_eq!(files.due, Some(deadline));
        assert!(!path.exists());
        files.due = Some(Instant::now());
        files.observe(project, false, &ctx);
        assert_eq!(Project::read(&path).unwrap().scene.name, "Latest");
        assert!(files.due.is_none());
    }
}
