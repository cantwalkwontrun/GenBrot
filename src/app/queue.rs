use super::*;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

struct Entry {
    request: VideoRequest,
    snapshot: Option<Project>,
    destination: PathBuf,
}

#[derive(Default)]
pub(super) struct Queue {
    waiting: VecDeque<Entry>,
    history: VecDeque<String>,
    current: Option<PathBuf>,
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
        if let Some(path) = self.current.take() {
            self.history
                .push_front(format!("{} · {status}", path.display()));
            self.history.truncate(32);
        }
        if self.waiting.is_empty() {
            self.running = false;
        }
    }
    pub fn checked(&self) -> bool {
        self.current.is_some()
    }
}

impl Studio {
    pub(super) fn has_exports(&self) -> bool {
        self.still.progress.is_some()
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
            self.queue.current = Some(entry.destination);
            self.run_video(ctx, VideoJob::Export, entry.request, entry.snapshot, true);
            if self.active_video.is_none() {
                ctx.request_repaint();
            }
        } else {
            self.queue.running = false;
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
                .add_enabled(self.queue.pending() > 0, egui::Button::new("Run queue"))
                .clicked()
            {
                self.queue.running = true;
                ui.ctx().request_repaint();
            }
        });
        let q = &mut self.queue;
        if !q.message.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &q.message);
        }
        if let Some(path) = &q.current {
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
                for message in &q.history {
                    ui.small(message);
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
        assert!(app.queue.history[0].contains("three.mp4"));
        assert!(app.queue.history[2].contains("one.mp4"));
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
}
