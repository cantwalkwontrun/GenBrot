use super::*;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

#[derive(Clone)]
struct Entry {
    request: VideoRequest,
    snapshot: Option<Project>,
    destination: PathBuf,
}

struct Outcome {
    text: String,
    retry: Option<Entry>,
    success: bool,
}
struct Task {
    handle: std::thread::JoinHandle<String>,
    control: Arc<VideoControl>,
    copying: bool,
}
#[derive(Default)]
pub(super) struct Queue {
    waiting: VecDeque<Entry>,
    history: VecDeque<Outcome>,
    current: Option<Entry>,
    started: Option<Instant>,
    pub success: bool,
    pub recoveries: Vec<PathBuf>,
    task: Option<Task>,
    report: String,
    pub destination: Option<PathBuf>,
    pub running: bool,
    message: String,
}

fn same_path(a: &Path, b: &Path) -> bool {
    a == b
        || (cfg!(windows)
            && a.to_string_lossy()
                .eq_ignore_ascii_case(&b.to_string_lossy()))
}

impl Queue {
    pub fn pending(&self) -> usize {
        self.waiting.len()
    }
    pub fn reserved(&self, path: &Path) -> bool {
        self.waiting.iter().any(|e| same_path(&e.destination, path))
    }
    pub fn finish(&mut self, status: &str) {
        if let Some(entry) = self.current.take() {
            let elapsed = self
                .started
                .take()
                .map_or(0., |t| t.elapsed().as_secs_f32());
            let success = std::mem::take(&mut self.success);
            self.history.push_front(Outcome {
                text: format!(
                    "{} · {elapsed:.1} s · {status}",
                    entry.destination.display()
                ),
                retry: (!success).then_some(entry),
                success,
            });
        }
        if self.waiting.is_empty() {
            self.running = false;
        }
    }
    pub fn handoff(
        &mut self,
        request: &VideoRequest,
        snapshot: &Option<Project>,
    ) -> Result<(), String> {
        let path = std::path::absolute(request.options.output.trim()).map_err(|e| e.to_string())?;
        if self.reserved(&path) {
            return Err("Output already reserved by the queue.".into());
        }
        if let Some(current) = &mut self.current {
            current.destination = path.clone();
            current.request = request.clone();
            current.snapshot = snapshot.clone();
        }
        self.destination = Some(path);
        Ok(())
    }
    fn launch(
        &mut self,
        ctx: &egui::Context,
        copying: bool,
        run: impl FnOnce(&VideoControl) -> String + Send + 'static,
    ) {
        let control = Arc::new(VideoControl::new());
        let stop = control.clone();
        let ctx = ctx.clone();
        self.report.clear();
        self.message.clear();
        let handle = std::thread::spawn(move || {
            let result = run(&stop);
            ctx.request_repaint();
            result
        });
        self.task = Some(Task {
            control,
            handle,
            copying,
        });
    }
    pub fn tools_busy(&self) -> bool {
        self.task
            .as_ref()
            .is_some_and(|task| !task.handle.is_finished())
    }
    pub fn shutdown(&mut self) {
        if let Some(task) = self.task.take() {
            task.control.cancel();
            let _ = task.handle.join();
        }
    }
    pub fn checked(&self) -> bool {
        self.current.is_some()
    }
}

impl Studio {
    pub(super) fn has_exports(&self) -> bool {
        self.still.progress.is_some()
            || self
                .queue
                .task
                .as_ref()
                .is_some_and(|t| t.copying && !t.handle.is_finished())
            || self.active_video.is_some()
            || self.queue.pending() > 0
            || self.queue.checked()
    }

    fn enqueue(&mut self) -> Result<(), String> {
        if self.queue.pending() >= 64 {
            return Err("Queue full. Finish or remove a job first.".into());
        }
        let formula = self.formula.active().map_err(str::to_owned)?;
        if self.coordinate_dirty && !self.apply_coordinate_inputs() {
            return Err("Apply valid coordinates before queuing.".into());
        }
        let mut request = self.video_request(formula);
        video::validate(&request)?;
        let destination =
            std::path::absolute(request.options.output.trim()).map_err(|e| e.to_string())?;
        if self.queue.reserved(&destination)
            || self.checked.as_ref().is_some_and(|checked| {
                std::path::absolute(checked.request.options.output.trim())
                    .is_ok_and(|p| same_path(&p, &destination))
            })
            || self
                .queue
                .destination
                .as_ref()
                .is_some_and(|p| same_path(p, &destination))
        {
            return Err("That filename is already in use. Generate a new output name.".into());
        }
        request.options.output = destination.to_string_lossy().into_owned();
        let snapshot = self.checkpoint_snapshot(&request);
        self.queue.waiting.push_back(Entry {
            request,
            snapshot,
            destination,
        });
        Ok(())
    }

    pub(super) fn advance_queue(&mut self, ctx: &egui::Context) {
        if self.prompt.is_some() || self.closing || self.active_video.is_some() {
            return;
        }
        if let Some(checked) = &self.checked {
            if self.queue.checked()
                && checked.report.problem.is_none()
                && !checked.storage_warning()
            {
                let ready = self.checked.take().unwrap();
                self.confirm_export(ctx, *ready);
            }
            return;
        }
        if self.queue.checked() {
            self.queue.finish(&self.video_status);
        }
        if !self.queue.running {
            return;
        }
        if let Some(entry) = self.queue.waiting.pop_front() {
            self.queue.started = Some(Instant::now());
            self.queue.current = Some(entry.clone());
            self.run_video(ctx, VideoJob::Export, entry.request, entry.snapshot, true);
            if self.active_video.is_none() {
                ctx.request_repaint();
            }
        } else {
            self.queue.running = false;
        }
    }

    fn export_tools(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if let Some(t) = &self.queue.task {
            if t.handle.is_finished() {
                let t = self.queue.task.take().unwrap();
                self.queue.report = t.handle.join().unwrap_or_else(|_| "Worker stopped.".into());
            } else {
                ui.spinner();
                if t.copying {
                    ui.label("Saving recovered video…");
                } else if ui.button("Cancel checkpoint scan").clicked() {
                    t.control.cancel();
                }
                ctx.request_repaint_after(Duration::from_millis(120));
                return;
            }
        }
        if !self.queue.report.is_empty() {
            egui::ScrollArea::vertical()
                .id_salt("scan_results")
                .max_height(156.)
                .show(ui, |ui| {
                    ui.small(&self.queue.report);
                });
            if ui.button("Dismiss report").clicked() {
                self.queue.report.clear();
            }
        }
        if self.active_video.is_some() || self.checked.is_some() || self.queue.running {
            return;
        }
        let mut jobs = Vec::new();
        if self.video_options.checkpoints && ui.button("Inspect current checkpoints").clicked() {
            if self.coordinate_dirty {
                self.queue.message = "Apply coordinates first.".into();
                return;
            }
            match self.formula.active() {
                Ok(formula) => jobs.push(self.video_request(formula)),
                Err(e) => {
                    self.queue.message = e.into();
                    return;
                }
            }
        }
        if self
            .queue
            .waiting
            .iter()
            .any(|e| e.request.options.checkpoints)
            && ui.button("Scan queued checkpoints").clicked()
        {
            jobs.extend(
                self.queue
                    .waiting
                    .iter()
                    .filter(|e| e.request.options.checkpoints)
                    .map(|e| e.request.clone()),
            );
        }
        if !jobs.is_empty() {
            self.queue.launch(&ctx, false, move |control| {
                let mut report = String::new();
                for job in jobs {
                    let result = video::scan_frames(&job, control).unwrap_or_else(|e| e);
                    report.push_str(&format!("{}\n{result}\n", job.options.output));
                    if control.is_cancelled() {
                        break;
                    }
                }
                report
            });
            return;
        }
        let mut source = None;
        for (i, path) in self.queue.recoveries.iter().enumerate() {
            ui.push_id(i, |ui| {
                ui.label(format!("Finished clip · {}", path.display()));
                if ui.button("Save recovered MP4 as…").clicked() {
                    source = Some(path.clone());
                }
            });
        }
        if let Some(source) = source
            && let Some(mut path) = rfd::FileDialog::new()
                .add_filter("MP4", &["mp4"])
                .set_file_name("Recovered.mp4")
                .save_file()
        {
            if path.extension().is_none() {
                path.set_extension("mp4");
            }
            if self.queue.reserved(&path) {
                self.queue.message = "Filename already reserved.".into();
                return;
            }
            self.queue.launch(&ctx, true, move |_| {
                match video::save_recovered(&source, &path) {
                    Ok(()) => format!("Saved {}. Recovery original retained.", path.display()),
                    Err(e) => format!("Could not save copy. {e}"),
                }
            });
        }
    }

    pub(super) fn queue_controls(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let add = ui.add_enabled(self.formula.can_render(), egui::Button::new("Add to queue"));
            if add
                .on_hover_text(
                    "Capture this scene and output settings. Choose a separate filename per job.",
                )
                .clicked()
            {
                self.queue.message = self.enqueue().err().unwrap_or_default();
            }
            if self.queue.running {
                if ui.button("Pause after current").clicked() {
                    self.queue.running = false;
                }
            } else if ui
                .add_enabled(
                    self.queue.pending() > 0 && !self.queue.tools_busy(),
                    egui::Button::new("Run queue"),
                )
                .clicked()
            {
                self.queue.running = true;
                ui.ctx().request_repaint();
            }
        });
        self.export_tools(ui);
        let q = &mut self.queue;
        if !q.message.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &q.message);
        }
        if let Some(entry) = &q.current {
            let path = &entry.destination;
            ui.add(egui::Label::new(format!("Active · {}", path.display())).truncate())
                .on_hover_text(path.display().to_string());
        }
        if !q.waiting.is_empty() {
            ui.small(format!("{} waiting · jobs run in order after automatic checks. Closing GenBrot clears the queue.",q.pending()));
            let mut change = None;
            egui::ScrollArea::vertical()
                .id_salt("waiting-jobs")
                .max_height(138.)
                .show(ui, |ui| {
                    for (i, entry) in q.waiting.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let name = entry
                                .destination
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy();
                            let opts = &entry.request.options;
                            ui.add_sized(
                                [(ui.available_width() - 117.).max(70.), 24.],
                                egui::Label::new(format!("{}. {name}", i + 1)).truncate(),
                            )
                            .on_hover_text(format!(
                                "{}\n{} × {} · {:.3} s · {}",
                                entry.destination.display(),
                                opts.width,
                                opts.height,
                                opts.output_seconds(),
                                entry.request.backend.label()
                            ));
                            if ui
                                .add_enabled(i > 0, egui::Button::new("↑"))
                                .on_hover_text("Move up")
                                .clicked()
                            {
                                change = Some((i, true));
                            }
                            if ui.button("Remove").clicked() {
                                change = Some((i, false));
                            }
                        });
                    }
                });
            if let Some((i, move_up)) = change {
                if move_up {
                    q.waiting.swap(i, i - 1);
                } else {
                    q.waiting.remove(i);
                }
                q.message.clear();
            }
        }
        if !q.history.is_empty() {
            ui.collapsing("Queue results", |ui| {
                let completed = q.history.iter().filter(|o| o.success).count();
                ui.label(format!(
                    "Session · {completed} saved · {} failed, stopped or skipped",
                    q.history.len() - completed
                ));
                let mut retry = None;
                egui::ScrollArea::vertical()
                    .id_salt("job_results")
                    .max_height(200.)
                    .show(ui, |ui| {
                        for (index, outcome) in q.history.iter().enumerate() {
                            ui.push_id(index, |ui| {
                                ui.small(&outcome.text);
                                if outcome.retry.is_some() && ui.button("Retry in queue").clicked()
                                {
                                    retry = Some(index);
                                }
                            });
                        }
                    });
                if let Some(i) = retry {
                    let entry = q.history[i].retry.as_ref().unwrap();
                    let dest = &entry.destination;
                    if q.pending() >= 64
                        || q.reserved(dest)
                        || q.destination.as_ref().is_some_and(|p| same_path(p, dest))
                        || self
                            .checked
                            .as_ref()
                            .is_some_and(|ready| same_path(&ready.report.destination, dest))
                    {
                        q.message = "Queue full or filename already reserved.".into();
                    } else {
                        let mut entry = q.history[i].retry.take().unwrap();
                        entry
                            .request
                            .options
                            .ffmpeg
                            .clone_from(&self.video_options.ffmpeg);
                        q.waiting.push_back(entry);
                        q.message.clear();
                    }
                }
                if ui.button("Clear results").clicked() {
                    q.history.clear();
                }
            });
        }
        ui.separator();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_output_is_unique_and_captured_scene_survives_edits() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = Studio::with_context(&ctx);
        app.video_options.output = dir.path().join("one.mp4").to_string_lossy().into_owned();
        app.video_options.checkpoints = true;
        app.video_options.repeat_count = 3;
        app.video_options.fit_duration(10.14);
        app.video_options.blend_frames = 7;
        app.formula.load(Some(JULIA.settings()));
        let zoom = app.view.zoom;
        app.enqueue().unwrap();
        assert!(app.enqueue().unwrap_err().contains("already in use"));
        app.video_options.repeat_count = 1;
        app.view.zoom += 0.5;
        app.formula.enabled = false;
        let entry = &app.queue.waiting[0];
        assert_eq!(entry.request.options.repeat_count, 3);
        assert_eq!(entry.request.start.zoom, zoom);
        assert!(entry.request.formula.is_some());
        assert_eq!(entry.snapshot.as_ref().unwrap().video.blend_frames, 7);
        assert!(app.has_exports());
        assert!(!app.confirm_change(Departure::Close));
    }

    #[test]
    #[ignore = "requires FFmpeg"]
    fn queue_runs_in_order_and_checks_each_destination_again() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = Studio::with_context(&ctx);
        app.video_options.width = 80;
        app.video_options.height = 64;
        app.video_options.fps = 6;
        app.video_options.seconds = 1.;
        app.video_options.blend_frames = 3;
        app.video_options.checkpoints = true;
        app.iterations = 64;
        for file in ["one.mp4", "two.mp4", "three.mp4"] {
            app.video_options.output = dir.path().join(file).to_string_lossy().into_owned();
            app.enqueue().unwrap();
            app.iterations += 32;
        }
        std::fs::write(dir.path().join("two.mp4"), b"unrelated").unwrap();
        app.queue.running = true;
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut conflict = false;
        while app.has_exports() {
            app.receive_video();
            app.advance_queue(&ctx);
            if let Some(blocked) = app.checked.take() {
                assert!(
                    blocked
                        .report
                        .problem
                        .as_ref()
                        .is_some_and(|msg| msg.contains("exists"))
                );
                assert!(blocked.report.destination.ends_with("two.mp4"));
                app.queue.finish("Skipped");
                conflict = true;
            }
            assert!(Instant::now() < deadline, "{}", app.video_status);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(conflict);
        assert_eq!(app.queue.history.len(), 3);
        assert!(app.queue.history[0].text.contains("three.mp4"));
        assert!(app.queue.history[2].text.contains("one.mp4"));
        for (file, iterations) in [("one.mp4", 64), ("three.mp4", 128)] {
            assert!(dir.path().join(file).metadata().unwrap().len() > 32);
            let snapshot =
                Project::read(&dir.path().join(format!("{file}.frames/resume.mandelbrot")))
                    .unwrap();
            assert_eq!(snapshot.video.iterations, iterations);
        }
        assert_eq!(
            std::fs::read(dir.path().join("two.mp4")).unwrap(),
            b"unrelated"
        );
    }

    #[test]
    fn resume_honours_waiting_destinations_and_renames_follow_the_job() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = Studio::with_context(&ctx);
        app.video_options.output = dir.path().join("paused.mp4").to_string_lossy().into_owned();
        app.video_options.checkpoints = true;
        app.enqueue().unwrap();
        let mut entry = app.queue.waiting[0].clone();
        let mut project = entry.snapshot.clone().unwrap();
        let request = project.checkpoint_request().unwrap();
        app.run_video(&ctx, VideoJob::Export, request, Some(project), true);
        assert!(app.active_video.is_none());
        assert!(app.video_status.contains("reserved"));
        app.queue.current = app.queue.waiting.pop_front();
        entry.request.options.output = dir
            .path()
            .join("renamed.mp4")
            .to_string_lossy()
            .into_owned();
        app.queue.handoff(&entry.request, &entry.snapshot).unwrap();
        assert!(
            app.queue
                .current
                .as_ref()
                .unwrap()
                .destination
                .ends_with("renamed.mp4")
        );
        app.queue.finish("failed");
        for _ in 1..64 {
            app.queue.current = Some(entry.clone());
            app.queue.success = true;
            app.queue.finish("saved");
        }
        assert_eq!(app.queue.history.len(), 64);
        assert!(app.queue.history[63].text.contains("renamed.mp4"));
        assert!(app.queue.history[63].retry.is_some());
    }
}
