use super::*;

#[derive(Default)]
pub(super) struct Performance {
    check: Option<std::thread::JoinHandle<String>>,
    cancel: Arc<AtomicU64>,
    summary: String,
    pub adaptive_edge: usize,
    requested: std::collections::VecDeque<(u64, Instant, bool)>,
    pub diagnostics: bool,
    pub displayed_at: Option<Instant>,
    pub shown_grid: Option<Timing>,
    pub latency_ms: f32,
}
impl Performance {
    pub fn start_frame(&mut self, generation: u64, moving: bool) {
        // Bound superseded requests while allowing geometry and colour to overlap.
        if self.requested.len() >= 32 {
            self.requested.pop_front();
        }
        self.requested
            .push_back((generation, Instant::now(), moving));
    }
    pub fn finish_frame(
        &mut self,
        frame: &colour_worker::Frame,
        settings: &Appearance,
        compute: Duration,
    ) {
        self.displayed_at = Some(Instant::now());
        if frame.preview {
            return;
        }
        let Some(i) = self
            .requested
            .iter()
            .position(|(g, ..)| *g == frame.generation)
        else {
            return;
        };
        let (_, started, moving) = self.requested[i];
        self.requested.drain(..=i);
        self.latency_ms = started.elapsed().as_secs_f32() * 1000.;
        if moving && settings.adaptive && settings.fast_motion {
            let pixels = frame.size[0].max(frame.size[1]) as f32;
            let target = 1000. / settings.target_fps as f32;
            // UI wakeups add two display ticks. Adapt to worker time so
            // even a fast render can grow above the selected floor.
            let ms = (compute.as_secs_f32() * 1000.).max(1.);
            let scale = (target * 0.65 / ms).sqrt().clamp(0.72, 1.30);
            if (scale - 1.).abs() > 0.08 {
                self.adaptive_edge =
                    ((pixels * scale / 32.).round() as usize * 32).clamp(settings.floor, 3840);
            }
        }
    }
}
impl Drop for Performance {
    fn drop(&mut self) {
        self.cancel.store(0, Ordering::Relaxed);
        if let Some(worker) = self.check.take() {
            let _ = worker.join();
        }
    }
}

// Benchmark actual geometry with warm pipelines. A precision fallback is
// reported as such and can never be selected as a GPU win.
fn compare(request: &RenderRequest, current: &AtomicU64) -> Option<(Backend, String)> {
    let mut timings = [Duration::ZERO; 2];
    for round in 0..4 {
        for index in if round % 2 == 0 { [0, 1] } else { [1, 0] } {
            let backend = [Backend::Cpu, Backend::Gpu][index];
            let start = Instant::now();
            let frame = fractal::render_on(backend, request, current, false)?;
            if backend == Backend::Gpu && !frame.renderer.starts_with("GPU") {
                return Some((Backend::Cpu, frame.renderer));
            }
            if round > 0 {
                timings[index] += start.elapsed();
            }
        }
    }
    let winner = if timings[1] < timings[0] {
        Backend::Gpu
    } else {
        Backend::Cpu
    };
    Some((
        winner,
        format!(
            "{} × {} · CPU {:.1} ms · GPU {:.1} ms",
            request.width,
            request.height,
            timings[0].as_secs_f64() * 1000. / 3.,
            timings[1].as_secs_f64() * 1000. / 3.
        ),
    ))
}

impl Studio {
    fn ready_to_compare(&self) -> bool {
        !self.rendering
            && !self.needs_render
            && !self.fast_preview
            && self.formula.can_render()
            && self.still.source.is_some()
            && self.png_frame().is_some()
            && self.active_video.is_none()
    }

    fn start_comparison(&mut self, ctx: &egui::Context) {
        let Some(source) = self.still.source.as_ref() else {
            return;
        };
        let mut request = source.request.clone();
        request.generation = 1;
        request.samples = still::fitting_samples(
            request.width,
            request.height,
            request.samples,
            source.fade.is_some(),
        );
        let ctx = ctx.clone();
        let perf = &mut self.performance;
        let cancel = perf.cancel.clone();
        cancel.store(1, Ordering::Relaxed);
        perf.summary = "Comparing processors…".into();
        perf.check = Some(std::thread::spawn(move || {
            let text = match compare(&request, &cancel) {
                Some((backend, details)) => format!("{details} · Recommended {}", backend.label()),
                None => "Benchmark stopped".into(),
            };
            ctx.request_repaint();
            text
        }));
    }

    pub(super) fn benchmark_controls(&mut self, ui: &mut egui::Ui) {
        if self.performance.check.is_some(){
            if ui.button("Cancel benchmark").clicked(){self.performance.cancel.store(0,Ordering::Relaxed);}
        } else if ui.add_enabled(self.ready_to_compare(),egui::Button::new("Benchmark CPU + GPU"))
            .on_hover_text("Compare this preview using three warm renders each. Select the recommended processor above.")
            .clicked()
        {
            self.start_comparison(ui.ctx());
        }
        ui.checkbox(&mut self.performance.diagnostics, "Live render diagnostics");
        if self.performance.diagnostics {
            self.diagnostics_ui(ui);
        }
        ui.checkbox(&mut self.appearance.auto_benchmark,"Benchmark at startup")
            .on_hover_text("Compare the first settled view once per launch. Your processor selection stays unchanged.");
        if !self.performance.summary.is_empty() {
            ui.small(&self.performance.summary);
        }
    }
    fn diagnostics_ui(&self, ui: &mut egui::Ui) {
        let generation = self.generation.load(Ordering::Relaxed);
        let perf = &self.performance;
        let requested = self.still.source.as_ref().map(|s| &s.request);
        let display = self.displayed.as_ref();
        let pose = |view: &View| {
            format!(
                "{} · {} · 10^{:.3}×",
                Studio::coordinate_text(&view.re),
                Studio::coordinate_text(&view.im),
                view.zoom
            )
        };
        if let Some(q) = requested {
            ui.small(format!(
                "Requested #{generation} · {} × {} · {}",
                q.width,
                q.height,
                self.backend.label()
            ))
            .on_hover_text(pose(&q.view));
        }
        if self.timeline.preview {
            let number = |time: Option<f64>, grid: Option<Timing>| {
                time.zip(grid).map_or_else(
                    || "…".to_string(),
                    |(s, t)| format!("{}", (s * t.fps as f64).round() as u32 + 1),
                )
            };
            ui.small(format!(
                "Source frame · requested {} · rendered {} · displayed {}",
                number(self.requested_timeline_time, self.requested_grid),
                number(self.rendered_timeline_time, self.rendered_grid),
                number(display.and_then(|f| f.time), self.performance.shown_grid)
            ));
        }
        if let Some(frame) = display {
            let age = perf.displayed_at.map_or(0., |t| t.elapsed().as_secs_f32());
            let label = ui.small(format!(
                "Shown #{} · {} × {} · {age:.1} s old",
                frame.generation, frame.size[0], frame.size[1]
            ));
            if let Some(camera) = &self.navigation.displayed {
                label.on_hover_text(pose(camera));
                if let Some(q) = requested {
                    let [x, y] = q.view.lens.inverse(
                        camera.re.sub(&q.view.re).to_f64() / q.view.span(),
                        camera.im.sub(&q.view.im).to_f64() / q.view.span(),
                    );
                    ui.small(format!("Camera lag · X {x:+.4} · Y {y:+.4} heights"));
                }
            }
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
        if let Some(r) = &self.rendered {
            ui.small(format!(
                "Computed #{} · {} · {:.1} ms",
                r.generation,
                r.renderer,
                r.elapsed.as_secs_f32() * 1000.
            ));
        }
        ui.small(format!(
            "Last full frame · {:.1} ms to display",
            perf.latency_ms
        ));
    }

    pub(super) fn receive_benchmark(&mut self, ctx: &egui::Context) {
        if self.appearance.auto_benchmark
            && self.performance.summary.is_empty()
            && self.ready_to_compare()
        {
            self.start_comparison(ctx);
        }
        let p = &mut self.performance;
        if let Some(worker) = &p.check {
            if worker.is_finished() {
                p.summary = p
                    .check
                    .take()
                    .unwrap()
                    .join()
                    .unwrap_or_else(|_| "Benchmark unavailable".into());
            } else {
                ctx.request_repaint_after(Duration::from_millis(150));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn automatic_comparison_handles_cancellation() {
        let mut s = Studio::with_context(&egui::Context::default());
        s.schedule(256, 144);
        let r = &s.still.source.as_ref().unwrap().request;
        assert!(compare(r, &AtomicU64::new(0)).is_none());
        let (_, msg) = compare(r, &AtomicU64::new(r.generation)).unwrap();
        assert!(msg.contains("CPU"));
    }
}
