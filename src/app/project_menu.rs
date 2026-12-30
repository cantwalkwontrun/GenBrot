use super::*;

impl Studio {
    pub(super) fn project_controls(&mut self, ui: &mut egui::Ui) {
        if ui.add(Mark::Folder.row("Open project…")).clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("GenBrot project", &["mandelbrot"])
                .pick_file()
        {
            ui.close();
            self.open_project(path, false);
        }
        if ui.add(Mark::Save.row("Save As…")).clicked() {
            ui.close();
            self.save_project(true);
        }
        ui.separator();
        if ui.add(Mark::Restore.row("Recover autosave…")).clicked()
            && let Some(root) = crate::project::recovery_path()
        {
            ui.close();
            self.recovery_browser = Some(recovery::Browser::new(
                root.with_file_name("Recovery"),
                0,
                ui.ctx(),
            ));
        }
        if ui.add(Mark::Folder.row("Browse recovery files…")).clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Autosaves", &["mandelbrot"])
                .pick_file()
        {
            ui.close();
            self.open_project(path, true);
        }
        if let Some(path) = crate::project::recovery_path()
            && path.is_file()
            && ui
                .add(Mark::History.row("Recover previous version’s autosave"))
                .clicked()
        {
            ui.close();
            self.open_project(path, true);
        }
        ui.separator();
        egui::CollapsingHeader::new((Mark::Keys.icon(), "My saved presets"))
            .show(ui, |ui| self.preset_controls(ui));
        ui.separator();
        if ui.add(Mark::Info.row("About GenBrot…")).clicked() {
            self.about_open = true;
            ui.close();
        }
        ui.weak(concat!("GenBrot v", env!("CARGO_PKG_VERSION")));
        ui.small(format!(
            "Project format {} · reads formats 1 and 2",
            crate::project::VERSION
        ));
        if ui.add(Mark::Update.row("Check for updates…")).clicked() {
            self.updates.start(ui.ctx(), true);
            ui.close();
        }
        ui.checkbox(&mut self.appearance.check_updates, "Check on startup")
            .on_hover_text("Ask GitHub for new GenBrot releases when the app starts.");
        if ui
            .add(Mark::Download.row("View updates on GitHub…"))
            .on_hover_text("Open the latest release and downloads in your browser.")
            .clicked()
        {
            ui.ctx().open_url(egui::OpenUrl::new_tab(
                "https://github.com/cantwalkwontrun/GenBrot/releases/latest",
            ));
            ui.close();
        }
    }
}
