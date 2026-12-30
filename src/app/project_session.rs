use super::*;

impl Studio {
    // The pan reference belongs to the edit session, never a saved file.
    pub(super) fn history_snapshot(&self) -> Project {
        let mut p = self.project_snapshot();
        p.pan_centre = self.pan_centre.clone();
        p.pan_links = self.follow_path.then_some(self.linked_points);
        p
    }
    pub(super) fn project_snapshot(&self) -> Project {
        let view = UserPreset {
            camera_move: None,
            name: "Project view".into(),
            real: self.view.re.storage_decimal(),
            imaginary: self.view.im.storage_decimal(),
            zoom: self.view.zoom,
            iterations: self.iterations,
            samples: self.samples,
            quality: self.quality,
            colours: self.colours.clone(),
            animation_speed: self.animation_speed,
            formula: None,
            timeline: None,
        };
        let mut project = Project::new(view, self.formula.draft(), self.video_options.clone());
        if self.video_follow_live {
            project.video.iterations = self.iterations;
            project.video.samples = self.samples;
        }
        project.coordinate_draft = self
            .coordinate_dirty
            .then(|| [self.coordinate_re.clone(), self.coordinate_im.clone()]);
        project.draft_conflict = self.coordinate_dirty.then_some(self.coordinate_conflict);
        project.inactive = self.formula.inactive.clone();
        project.custom_formula = self.formula.enabled;
        project.tracks = self.timeline.tracks.clone();
        project.playhead = self.timeline.position;
        let timing = self.video_timing();
        let index = self.timeline.output_frame(timing);
        project.repeat_frame =
            (index >= timing.frames() && index < project.video.output_frames()).then_some(index);
        project.timeline_open = self.timeline.open;
        project.timeline_preview = self.timeline.preview;
        project.backend = self.backend;
        project.animate_colours = self.animate;
        project.camera_start = self.video_start.as_ref().map(SavedView::from);
        project.camera_end = self.video_end.as_ref().map(SavedView::from);
        project.video_follow_live = self.video_follow_live;
        project
    }

    pub(super) fn apply_project(&mut self, project: Project) -> Result<(), String> {
        let view = project.scene.view()?;
        let start = project
            .camera_start
            .map(|camera| camera.view())
            .transpose()?;
        let end = project.camera_end.map(|camera| camera.view()).transpose()?;
        self.view = view;
        self.iterations = project.scene.iterations;
        self.samples = project.scene.samples;
        self.quality = project.scene.quality;
        self.colours = project.scene.colours;
        self.selected_colour_stop = 0;
        self.animate = project.animate_colours;
        self.animation_speed = project.scene.animation_speed;
        self.colour_motion = 0.0;
        self.last_animation = Instant::now();
        self.backend = project.backend;
        self.formula
            .restore(project.formula_draft, project.custom_formula);
        self.formula.inactive = project.inactive;
        self.timeline = TimelineEditor::default();
        self.timeline.open = project.timeline_open || project.timeline_preview;
        self.timeline.preview = project.timeline_preview;
        self.timeline.tracks = project.tracks;
        self.timeline.position = project.playhead;
        let executable = self.video_options.ffmpeg.clone();
        self.video_options = project.video;
        self.timeline.set_repeats(&self.video_options);
        self.timeline
            .restore_repeat_frame(self.video_timing(), project.repeat_frame);
        self.video_options.ffmpeg = executable;
        self.video_follow_live = project.video_follow_live;
        self.video_start = start;
        self.video_end = end;
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.rendering = false;
        self.needs_render = true;
        self.needs_colour = true;
        self.reset_pan_sliders();
        self.pan_centre = project.pan_centre;
        self.follow_path = project.pan_links.is_some();
        self.linked_points = project.pan_links.unwrap_or([true; 2]);
        self.sync_coordinates();
        if let Some([real, imaginary]) = project.coordinate_draft {
            self.coordinate_re = real;
            self.coordinate_im = imaginary;
            self.coordinate_dirty = true;
            self.coordinate_conflict = project.draft_conflict.unwrap_or(true);
        }
        Ok(())
    }

    pub(super) fn open_project(&mut self, path: std::path::PathBuf, recovery: bool) {
        if self.confirm_change(Departure::Open(path.clone(), recovery)) {
            self.read_project(path, recovery);
        }
    }

    pub(super) fn read_project(&mut self, path: std::path::PathBuf, recovery: bool) {
        // Saving can replace the exact file we are about to open.
        let recovery = recovery || crate::project::is_checkpoint(&path);
        let (project, version) = match Project::read_version(&path) {
            Ok(project) => project,
            Err(error) => {
                self.project_files.status = format!("Could not open project: {error}");
                return;
            }
        };
        if let Err(error) = self.apply_project(project) {
            self.project_files.status = error;
            return;
        }
        self.gallery.stop();
        self.gallery = Gallery::default();
        self.mapping = None;
        self.history = editing::History::default();
        self.history.skip = true;
        self.project_files.begin(
            (!recovery).then(|| (path.clone(), version)),
            &self.project_snapshot(),
            recovery,
        );
        self.project_files.status = if recovery {
            "Recovered. Use Save As to name this project.".into()
        } else {
            format!("Opened {}", path.display())
        };
    }

    pub(super) fn save_project(&mut self, save_as: bool) -> bool {
        // Validate first. Only move the camera once the write has succeeded.
        let mut snapshot = self.project_snapshot();
        if self.coordinate_dirty {
            if !self.coordinates_resolved() {
                return false;
            }
            if let Ok((re, im)) = self.parse_coordinate_inputs() {
                snapshot.scene.real = re.storage_decimal();
                snapshot.scene.imaginary = im.storage_decimal();
                snapshot.coordinate_draft = None;
                snapshot.draft_conflict = None;
            } else {
                self.project_files.status = "Fix the coordinate entry before saving.".into();
                return false;
            }
        }
        let destination = if save_as || self.project_files.path.is_none() {
            rfd::FileDialog::new()
                .add_filter("GenBrot project", &["mandelbrot"])
                .set_file_name("fractal.mandelbrot")
                .save_file()
        } else {
            self.project_files.path.clone()
        };
        let Some(mut path) = destination else {
            return false;
        };
        if path.extension().is_none() {
            path.set_extension("mandelbrot");
        }
        match self.project_files.save(path.clone(), &snapshot) {
            Ok(()) => {
                if self.coordinate_dirty {
                    self.apply_coordinate_inputs();
                }
                self.project_files.status = format!("Saved {}", path.display());
                true
            }
            Err(error) => {
                self.project_files.status = format!("Could not save project: {error}");
                false
            }
        }
    }
}
