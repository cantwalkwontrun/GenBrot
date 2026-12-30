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
    copy_destination: Option<PathBuf>,
}
#[derive(Default)]
pub(super) struct Queue {
    waiting: VecDeque<Entry>,
    history: VecDeque<Outcome>,
    current: Option<Entry>,
    started: Option<Instant>,
    pub success: bool,
    skip_decode: bool,
    pub recoveries: Vec<PathBuf>,
    task: Option<Task>,
    report: String,
    pub destination: Option<PathBuf>,
    pub running: bool,
    message: String,
}

// No file in the queue can also be another job's parent directory.
fn reservation_path(path: &Path) -> PathBuf {
    // File and intermediate folders may not exist yet. Normalising the
    // existing ancestor also resolves symlinks and verbatim Windows prefixes.
    for parent in path.ancestors() {
        if let Ok(root) = parent.canonicalize()
            && let Ok(tail) = path.strip_prefix(parent)
        {
            return root.join(tail);
        }
    }
    path.to_owned()
}
fn same_path(a: &Path, b: &Path) -> bool {
    let (a, b) = (&reservation_path(a), &reservation_path(b));
    // Keep the checkpoint namespace reserved even when the job switches
    // checkpoint mode during preflight or recovery.
    let folder = |p: &Path| {
        let mut s = p.as_os_str().to_owned();
        s.push(".frames");
        PathBuf::from(s)
    };
    related(a, b) || related(&folder(a), b) || related(a, &folder(b))
}
fn related(a: &Path, b: &Path) -> bool {
    a.ancestors().any(|p| equal_path(p, b)) || b.ancestors().skip(1).any(|p| equal_path(a, p))
}
fn equal_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};
        let wide = |p: &Path| p.as_os_str().encode_wide().collect::<Vec<_>>();
        let (a, b) = (wide(a), wide(b));
        // SAFETY: both buffers remain alive and have the specified number
        // of UTF-16 units for the duration of this synchronous comparison.
        unsafe {
            CompareStringOrdinal(a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32, 1)
                == CSTR_EQUAL
        }
    }
    #[cfg(not(windows))]
    false
}

impl Queue {
    pub fn pending(&self) -> usize {
        self.waiting.len()
    }
    pub fn reserved(&self, path: &Path) -> bool {
        self.task
            .as_ref()
            .filter(|task| !task.handle.is_finished())
            .and_then(|task| task.copy_destination.as_deref())
            .is_some_and(|dest| same_path(dest, path))
            || self.waiting.iter().any(|e| same_path(&e.destination, path))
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
                    "{} · {} · quality {} · {elapsed:.1} s · {status}",
                    entry.destination.display(),
                    entry.request.options.encoder.name(),
                    entry.request.options.quality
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
        copy_destination: Option<PathBuf>,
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
            copy_destination,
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
                .is_some_and(|t| t.copy_destination.is_some() && !t.handle.is_finished())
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
                && checked.report.fallback.is_none()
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
                if t.copy_destination.is_some() {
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
            self.queue.launch(&ctx, None, move |control| {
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
        if !self.queue.recoveries.is_empty() {
            let mut verify = !self.queue.skip_decode;
            ui.checkbox(&mut verify,"Check recovered video by decoding with FFmpeg").on_hover_text("Read the whole video track before saving a copy. The original is always retained.");
            self.queue.skip_decode = !verify;
        }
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
            if self.queue.reserved(&path)
                || self
                    .queue
                    .destination
                    .as_ref()
                    .is_some_and(|p| same_path(p, &path))
                || self
                    .checked
                    .as_ref()
                    .is_some_and(|j| same_path(&j.report.destination, &path))
            {
                self.queue.message = "Filename already reserved.".into();
                return;
            }
            let decoder = (!self.queue.skip_decode).then(|| self.video_options.ffmpeg.clone());
            self.queue.launch(
                &ctx,
                Some(path.clone()),
                move |control| match video::recover_copy(
                    &source,
                    &path,
                    decoder.as_deref(),
                    control,
                ) {
                    Ok(()) => format!(
                        "Copied {}. {} Original retained.",
                        path.display(),
                        if decoder.is_some() {
                            "Video decoded successfully."
                        } else {
                            "Playback unverified."
                        }
                    ),
                    Err(e) => format!("Could not save copy. {e}"),
                },
            );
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
    fn recovery_copy_reserves_destination_until_finished() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("clip.mp4");
        let mut studio = Studio::with_context(&ctx);
        let (release, wait) = mpsc::channel();
        studio.queue.launch(&ctx, Some(dest.clone()), move |_| {
            let _ = wait.recv_timeout(Duration::from_secs(10));
            String::new()
        });
        studio.video_options.output = dest.to_string_lossy().into_owned();
        assert!(studio.enqueue().unwrap_err().contains("already in use"));
        assert!(
            studio
                .queue
                .reserved(&dir.path().join("clip.mp4.frames/job.mp4"))
        );
        assert!(!studio.queue.reserved(&dir.path().join("other.mp4")));
        release.send(()).unwrap();
        studio.queue.shutdown();
        studio.enqueue().unwrap();
    }

    #[test]
    fn fallback_approval_survives_queue_rechecks_until_explicit_start() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut s = Studio::with_context(&ctx);
        s.video_options.output = dir.path().join("a.mp4").to_string_lossy().into_owned();
        s.video_options.encoder = Encoder::Hevc;
        s.video_options.quality = 0;
        s.video_options.checkpoints = true;
        s.enqueue().unwrap();
        s.queue.current = s.queue.waiting.pop_front();
        s.queue.running = true;
        for file in ["a.mp4", "fresh.mp4", "repaired.mp4"] {
            let e = s.queue.current.as_ref().unwrap();
            let mut request = e.request.clone();
            let mut snapshot = e.snapshot.clone();
            let destination = dir.path().join(file);
            request.options.output = destination.to_string_lossy().into_owned();
            snapshot
                .as_mut()
                .unwrap()
                .video
                .output
                .clone_from(&request.options.output);
            s.queue.handoff(&request, &snapshot).unwrap();
            s.checked = Some(Box::new(output::CheckedJob {
                job: VideoJob::Export,
                request,
                snapshot,
                accept_size: false,
                report: video::Preflight {
                    destination,
                    frames: 10,
                    poses: 1,
                    peak: (0., 0),
                    available: Some(1 << 30),
                    checkpoint_bytes: 0,
                    cache: String::new(),
                    repairable: false,
                    encoder: Encoder::Software.name().into(),
                    fallback: Some("hardware unavailable".into()),
                    problem: None,
                    processors: vec![],
                },
            }));
            s.advance_queue(&ctx);
            let ready = s.checked.as_ref().unwrap();
            assert!(s.active_video.is_none());
            assert_eq!(ready.request.options.encoder, Encoder::Hevc);
            assert_eq!(
                ready.snapshot.as_ref().unwrap().video.encoder,
                Encoder::Hevc
            );
        }
        let approved = s.checked.take().unwrap().approved();
        for o in [
            &approved.request.options,
            &approved.snapshot.as_ref().unwrap().video,
        ] {
            assert_eq!(o.encoder, Encoder::Software);
            assert_eq!(o.quality, 20);
        }
    }

    #[test]
    #[ignore = "requires FFmpeg and a device without 8K NVENC H.264"]
    fn fresh_name_rechecks_hardware_before_queued_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut studio = Studio::with_context(&ctx);
        let path = dir.path().join("check.mp4");
        studio.video_options.output = path.to_string_lossy().into_owned();
        studio.video_options.width = 7680;
        studio.video_options.height = 4320;
        studio.video_options.encoder = Encoder::Nvidia;
        studio.video_options.quality = 0;
        studio.video_options.checkpoints = true;
        studio.video_options.set_forward_frames(2);
        studio.backend = Backend::Cpu;
        studio.enqueue().unwrap();
        studio.queue.running = true;
        studio.advance_queue(&ctx);
        let check = |s: &mut Studio| {
            let deadline = Instant::now() + Duration::from_secs(45);
            while s.active_video.is_some() {
                assert!(Instant::now() < deadline, "{}", s.video_status);
                s.receive_video();
                std::thread::sleep(Duration::from_millis(10));
            }
            s.advance_queue(&ctx);
            let ready = s.checked.as_ref().expect("expected explicit review");
            assert!(ready.report.fallback.is_some());
            assert_eq!(ready.request.options.encoder, Encoder::Nvidia);
            assert_eq!(
                ready.snapshot.as_ref().unwrap().video.encoder,
                Encoder::Nvidia
            );
            assert!(s.active_video.is_none());
            ready.report.destination.clone()
        };
        assert_eq!(check(&mut studio), path);
        let mut draw = |events| {
            headless(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200., 900.),
                    )),
                    events,
                    ..Default::default()
                },
                |_| studio.show_check(&ctx),
            )
        };
        draw(vec![]);
        draw(vec![]);
        let p = draw(vec![])
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.job.text == "Fresh render under new name" => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
            .unwrap();
        let button = |pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        draw(vec![egui::Event::PointerMoved(p), button(true)]);
        draw(vec![button(false)]);
        assert!(studio.active_video.is_some());
        let fresh = check(&mut studio);
        assert_ne!(fresh, path);
        assert!(!fresh.exists() && !path.exists());
    }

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

#[cfg(all(test, windows))]
#[test]
fn unicode_aliases_and_oversize_checkpoint_names_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Studio::with_context(&egui::Context::default());
    s.video_options.output = dir.path().join("é.mp4").to_string_lossy().into_owned();
    s.enqueue().unwrap();
    s.video_options.output = dir.path().join("É.mp4").to_string_lossy().into_owned();
    assert!(s.enqueue().unwrap_err().contains("already in use"));
    s.video_options.output = dir
        .path()
        .join(format!("{}.mp4", "t".repeat(250)))
        .to_string_lossy()
        .into_owned();
    s.video_options.checkpoints = true;
    assert!(s.enqueue().unwrap_err().contains("Shorten"));
    assert!(
        video::Preflight::check(&s.video_request(None), &VideoControl::new())
            .err()
            .unwrap()
            .contains("Shorten")
    );
}

#[test]
fn ancestor_collisions_are_symmetric_and_component_aware() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("clip.mp4");
    let b = a.join("child.mp4");
    let c = dir.path().join("clip.mp4.frames/child.mp4");
    for (first, next) in [(&a, &b), (&b, &a), (&a, &c), (&c, &a)] {
        let mut s = Studio::with_context(&egui::Context::default());
        s.video_options.output = first.to_string_lossy().into_owned();
        s.enqueue().unwrap();
        s.video_options.output = next.to_string_lossy().into_owned();
        assert!(s.enqueue().is_err());
        assert!(s.queue.handoff(&s.video_request(None), &None).is_err());
        assert!(!s.queue.reserved(&dir.path().join("clip.mp4-copy.mp4")));
    }
}

#[cfg(all(test, windows))]
mod preview5_queue {
    use super::*;

    #[test]
    fn verbatim_alias_cannot_turn_a_queued_file_into_a_directory() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Studio::with_context(&egui::Context::default());
        let ordinary = d.path().join("movie.mp4");
        let verbatim = d.path().canonicalize().unwrap().join("movie.mp4");
        assert_ne!(ordinary.as_os_str(), verbatim.as_os_str());
        s.video_options.output = verbatim.join("inside.mp4").to_string_lossy().into_owned();
        s.enqueue().unwrap();
        s.video_options.output = ordinary.to_string_lossy().into_owned();
        assert!(
            s.enqueue().is_err(),
            "Both the verbatim child and ordinary parent file were accepted"
        );
    }

    #[test]
    fn trailing_directory_separator_must_not_redirect_checkpoint_inspection() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Studio::with_context(&egui::Context::default());
        s.video_options.output = format!("{}\\", d.path().join("movie.mp4").display());
        s.video_options.checkpoints = true;
        let req = s.video_request(None);
        assert!(
            video::validate(&req).is_err(),
            "A path ending in a directory separator was accepted"
        );
    }
}
