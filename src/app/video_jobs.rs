use super::*;

impl Studio {
    pub(super) fn video_timing(&self) -> Timing {
        Timing {
            fps: self.video_options.fps,
            seconds: self.video_options.seconds,
        }
    }
    pub(super) fn video_request(&self, formula: Option<Formula>) -> VideoRequest {
        let zoom_limit = self.zoom_limit();
        let start = self
            .video_start
            .clone()
            .unwrap_or_else(|| self.view.clone());
        let end = self.video_end.clone().unwrap_or_else(|| {
            let mut view = start.clone();
            view.zoom = (view.zoom + self.video_options.zoom_change).clamp(0.0, zoom_limit);
            view
        });
        let mut options = self.video_options.clone();
        if self.video_follow_live {
            options.iterations = self.iterations;
            options.samples = self.samples;
        }
        VideoRequest {
            options,
            backend: self.backend,
            start,
            end,
            colours: self.colours.clone(),
            formula,
            tracks: self.timeline.tracks.active(self.formula.parameters()),
        }
    }

    pub(super) fn start_video(&mut self, context: &egui::Context, job: VideoJob) {
        if self.active_video.is_some() {
            return;
        }
        let Ok(formula) = self.formula.active() else {
            self.video_status = "Fix the formula before exporting.".into();
            return;
        };
        if self.coordinate_dirty && !self.apply_coordinate_inputs() {
            self.video_status = "Fix the precise coordinates before exporting.".into();
            return;
        };
        let mut request = self.video_request(formula);
        if job == VideoJob::Draft
            && let Err(error) = request.make_draft_with_bars(self.pad_drafts)
        {
            self.video_status = error;
            return;
        }
        let snapshot = if job == VideoJob::Export {
            self.checkpoint_snapshot(&request)
        } else {
            None
        };
        self.run_video(context, job, request, snapshot, job != VideoJob::Estimate);
    }

    pub(super) fn checkpoint_snapshot(&self, request: &VideoRequest) -> Option<Project> {
        request.options.checkpoints.then(|| {
            let mut snapshot = self.project_snapshot();
            snapshot.video = request.options.clone();
            snapshot.camera_start = Some(SavedView::from(&request.start));
            snapshot.camera_end = Some(SavedView::from(&request.end));
            snapshot.video_follow_live = false;
            snapshot
        })
    }

    pub(super) fn resume_original(&mut self, ctx: &egui::Context) {
        let mut picker = rfd::FileDialog::new().add_filter("Checkpoint project", &["mandelbrot"]);
        let folder =
            std::path::PathBuf::from(format!("{}.frames", self.video_options.output.trim()));
        if folder.is_dir() {
            picker = picker.set_directory(folder);
        }
        let Some(path) = picker
            .set_title("Choose resume.mandelbrot in the MP4 frames folder")
            .pick_file()
        else {
            return;
        };
        let prepare = || -> Result<_, String> {
            let mut snapshot = Project::read(&path)?;
            let output = path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .and_then(|s| s.strip_suffix(".frames"))
                .ok_or("Select a project inside an MP4 frames folder.")?;
            if !snapshot.video.checkpoints || !path.with_file_name("settings.json").is_file() {
                return Err("Select the resume project saved beside the frames.".into());
            }
            snapshot.video.output = path
                .parent()
                .unwrap()
                .with_file_name(output)
                .to_string_lossy()
                .into_owned();
            snapshot.video.ffmpeg.clone_from(&self.video_options.ffmpeg);
            let request = snapshot.checkpoint_request()?;
            Ok((request, snapshot))
        };
        match prepare() {
            Ok((request, snapshot)) => {
                self.run_video(ctx, VideoJob::Export, request, Some(snapshot), true)
            }
            Err(error) => self.video_status = error,
        }
    }

    pub(super) fn run_video(
        &mut self,
        context: &egui::Context,
        job: VideoJob,
        request: VideoRequest,
        snapshot: Option<Project>,
        checking: bool,
    ) {
        self.spawn_video(context, job, request, snapshot, checking, false);
    }
    pub(super) fn spawn_video(
        &mut self,
        context: &egui::Context,
        job: VideoJob,
        request: VideoRequest,
        snapshot: Option<Project>,
        checking: bool,
        repair: bool,
    ) {
        if job != VideoJob::Estimate
            && let Err(error) = self.queue.handoff(&request, &snapshot)
        {
            self.video_status = error;
            self.queue.finish(&self.video_status);
            context.request_repaint();
            return;
        }
        let resumable = !checking && snapshot.is_some();
        let control = Arc::new(VideoControl::new());
        let worker_control = Arc::clone(&control);
        let context = context.clone();
        let (sender, receiver) = mpsc::channel();
        match std::thread::Builder::new()
            .name("mandelbrot-video".into())
            .spawn(move || {
                if checking {
                    let report = (|| {
                        let backup = if repair {
                            Some(video::repair_with_progress(
                                &request,
                                snapshot.as_ref().ok_or("Missing project")?,
                                &worker_control,
                                |done, total| {
                                    let _ = sender.send(VideoEvent::Repair(done, total));
                                    context.request_repaint();
                                },
                            )?)
                        } else {
                            None
                        };
                        let mut report = video::Preflight::check(&request, &worker_control)?;
                        if let Some(saved) = backup {
                            report
                                .cache
                                .push_str(&format!(" · Backup saved to {}", saved.display()));
                        }
                        Ok::<_, String>(report)
                    })();
                    let result = report.map(|report| {
                        Box::new(output::CheckedJob {
                            job,
                            request,
                            snapshot,
                            report,
                            accept_size: false,
                        })
                    });
                    let _ = sender.send(VideoEvent::Checked(result));
                } else if job == VideoJob::Estimate {
                    let _ = sender.send(VideoEvent::Estimate(video::estimate(
                        &request,
                        &worker_control,
                    )));
                } else {
                    let result =
                        video::export(&request, snapshot.as_ref(), worker_control, |progress| {
                            let _ = sender.send(VideoEvent::Progress(progress));
                            context.request_repaint();
                        });
                    let _ = sender.send(VideoEvent::Finished(result));
                }
                context.request_repaint();
            }) {
            Ok(worker) => {
                self.video_progress = 0.0;
                self.video_status = if checking {
                    "Checking destination, checkpoints and encoder…"
                } else if job == VideoJob::Estimate {
                    "Measuring sample frames…"
                } else {
                    "Starting video export…"
                }
                .into();
                self.active_video = Some(ActiveVideo {
                    worker,
                    control,
                    receiver,
                    resumable,
                    job,
                });
            }
            Err(error) => {
                self.queue.destination = None;
                self.video_status = format!("Could not start video worker: {error}");
                self.queue.finish(&self.video_status);
            }
        }
    }

    pub(super) fn receive_video(&mut self) {
        let mut finished = false;
        if let Some(active) = &self.active_video {
            loop {
                let event = match active.receiver.try_recv() {
                    Ok(event) => event,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.video_status = "The video worker stopped unexpectedly.".into();
                        finished = true;
                        break;
                    }
                };
                match event {
                    VideoEvent::Repair(done, total) => {
                        self.video_progress = done as f32 / total.max(1) as f32;
                        self.video_status = if done == total {
                            "Rebuilding and checking resume project…".into()
                        } else {
                            format!(
                                "Backing up resume file · {:.1}% of {:.1} MiB",
                                self.video_progress * 100.,
                                total as f64 / 1048576.
                            )
                        };
                    }
                    VideoEvent::Progress(progress) => {
                        let done = progress.completed;
                        let total = progress.total;
                        self.video_progress = done as f32 / total as f32;
                        self.video_status = if done == total {
                            format!(
                                "Encoding and saving… · {} saved frames reused",
                                progress.reused
                            )
                        } else {
                            let backend = if progress.renderer.is_empty() {
                                "Saved frames"
                            } else {
                                &progress.renderer
                            };
                            format!(
                                "Frame {done} / {total} · {backend} · {} reused · about {} left",
                                progress.reused,
                                video::format_duration(progress.remaining)
                            )
                        };
                    }
                    VideoEvent::Finished(result) => {
                        self.queue.success = self.queue.checked() && result.is_ok();
                        if let Some(path) = active
                            .control
                            .recovered
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .take()
                        {
                            self.queue.recoveries.push(path);
                        }
                        self.video_status = match result {
                            Ok(path) => format!("Saved video: {}", path.display()),
                            Err(error) if active.control.checkpoint_ready.load(Ordering::Acquire) && error == "Export cancelled." => {
                                "Export paused. Use Resume original export and select resume.mandelbrot in the frames folder.".into()
                            }
                            Err(error) => error,
                        };
                        finished = true;
                        break;
                    }
                    VideoEvent::Checked(result) => {
                        match result {
                            Ok(ready) if !active.control.is_cancelled() => {
                                self.checked = Some(ready);
                                self.video_status.clear();
                            }
                            Ok(_) => self.video_status = "Check cancelled.".into(),
                            Err(error) => self.video_status = error,
                        }
                        finished = true;
                        break;
                    }
                    VideoEvent::Estimate(result) => {
                        self.video_status = result.unwrap_or_else(|error| error);
                        finished = true;
                        break;
                    }
                }
            }
        }
        if finished && let Some(active) = self.active_video.take() {
            let _ = active.worker.join();
            self.queue.destination = None;
            if self.checked.is_none() {
                self.queue.finish(&self.video_status);
            }
        }
    }
}
