use super::*;

impl Studio {
    pub(super) fn png_frame(&self) -> Option<&Arc<colour_worker::Frame>> {
        self.displayed.as_ref().filter(|frame| {
            self.png_worker.is_none()
                && !self.timeline.is_moving()
                && !self.fast_preview
                && !self.rendering
                && !self.needs_render
                && self.formula.can_render()
                && !frame.preview
                && frame.generation == self.generation.load(Ordering::Relaxed)
                && self.timeline.preview == frame.time.is_some()
        })
    }

    pub(super) fn start_png(&mut self, frame: Arc<colour_worker::Frame>, path: std::path::PathBuf) {
        self.write_png(path, move |path| {
            frame.save_png(path).map_err(|e| e.to_string())
        });
    }

    pub(super) fn write_png(
        &mut self,
        path: std::path::PathBuf,
        save: impl FnOnce(&std::path::Path) -> Result<(), String> + Send + 'static,
    ) {
        let worker = std::thread::Builder::new()
            .name("save-png".into())
            .spawn(move || {
                if crate::project::is_checkpoint(&path) {
                    return Err("Choose a PNG path outside the protected video checkpoints.".into());
                }
                let folder = path.parent().ok_or("Invalid PNG destination")?;
                std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
                let dest = video::publication_path(&path)?;
                let folder = dest.parent().ok_or("Missing PNG folder")?;
                let file = tempfile::Builder::new()
                    .suffix(".png")
                    .tempfile_in(folder)
                    .map_err(|e| e.to_string())?;
                save(file.path())?;
                file.as_file().sync_all().map_err(|e| e.to_string())?;
                file.persist(&dest).map_err(|e| e.to_string())?;
                Ok(path)
            });
        match worker {
            Ok(handle) => {
                self.png_worker = Some(handle);
                self.png_status = "Saving PNG…".into();
            }
            Err(error) => {
                self.still.progress = None;
                self.png_status = format!("Couldn't save PNG. {error}");
            }
        }
    }

    pub(super) fn receive_png(&mut self, context: &egui::Context) {
        if let Some(worker) = &self.png_worker {
            if !worker.is_finished() {
                context.request_repaint_after(Duration::from_millis(50));
                return;
            }
            let result = self.png_worker.take().unwrap().join();
            self.still.progress = None;
            self.png_status = match result {
                Ok(Ok(path)) => format!("PNG saved to {}", path.display()),
                Ok(Err(error)) if error == "Cancelled" => "PNG export cancelled.".into(),
                Ok(Err(error)) => format!("Couldn't save PNG. {error}"),
                Err(_) => "Couldn't save PNG. The image worker stopped.".into(),
            };
        }
    }
}
