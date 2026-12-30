use super::*;
use crate::formula::FormulaSettings;
use crate::timeline::Tracks;

#[derive(Default)]
pub(super) struct History {
    undo: Vec<(Project, bool, bool)>,
    redo: Vec<(Project, bool, bool)>,
    gesture: Option<Project>,
    pub skip: bool,
    removed: Option<String>,
}

impl History {
    pub fn cancel(&mut self) -> Option<Project> {
        let origin = self.gesture.take()?;
        self.skip = true;
        Some(origin)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn observe(&mut self, previous: Project, current: &Project, down: bool) {
        if self.skip {
            self.gesture = None;
            return;
        }
        if down {
            self.gesture.get_or_insert(previous);
            return;
        }
        let previous = self.gesture.take().unwrap_or(previous);
        if previous == *current {
            return;
        }
        // Navigation through an animation is not a project edit.
        let mut comparable = previous.clone();
        comparable.pan_centre = current.pan_centre.clone();
        comparable.pan_links = current.pan_links;
        comparable.playhead = current.playhead;
        comparable.repeat_frame = current.repeat_frame;
        comparable.timeline_preview = current.timeline_preview;
        comparable.timeline_open = current.timeline_open;
        comparable.video.ffmpeg.clone_from(&current.video.ffmpeg);
        if comparable == *current {
            return;
        }
        if self.undo.len() == 48 {
            self.undo.remove(0);
        }
        let a = &previous.scene.colours;
        let b = &current.scene.colours;
        fn deleted<const N: usize>(
            old: &crate::cinema::Keys<N>,
            new: &crate::cinema::Keys<N>,
        ) -> Option<crate::timeline::Position> {
            if old.len() != new.len() + 1 {
                return None;
            }
            let i = old
                .iter()
                .zip(new)
                .position(|(x, y)| x != y)
                .unwrap_or(new.len());
            (old[i + 1..] == new[i..]).then_some(old[i].0)
        }
        self.removed = deleted(&a.camera.keys, &b.camera.keys)
            .map(|p| ("Camera", p))
            .or_else(|| deleted(&a.effects.keys, &b.effects.keys).map(|p| ("Effects", p)))
            .map(|(name, p)| {
                format!(
                    "Removed {name} key at {:.6} s",
                    previous.video.timing().seconds_at(p)
                )
            });
        let captures = previous.camera_start != current.camera_start
            || previous.camera_end != current.camera_end;
        let links = captures && previous.pan_links != current.pan_links;
        let origin = previous.scene.real != current.scene.real
            || previous.scene.imaginary != current.scene.imaginary
            || previous.scene.zoom != current.scene.zoom
            || captures;
        self.undo.push((previous, links, origin));
        self.redo.clear();
    }

    pub fn step(&mut self, undo: bool, current: Project) -> Option<Project> {
        // Commit the active drag before selecting an undo target.
        if let Some(origin) = self.gesture.take() {
            self.observe(origin, &current, false);
        }
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let (mut project, links, origin) = from.pop()?;
        if !links {
            project.pan_links = current.pan_links;
        }
        if !origin {
            project.pan_centre = current.pan_centre.clone();
        }
        self.removed = None;
        to.push((current, links, origin));
        self.skip = true;
        self.gesture = None;
        Some(project)
    }
}

pub(super) struct Mapping {
    settings: FormulaSettings,
    scene: Option<GalleryChoice>,
    targets: Vec<Option<String>>,
    replace: bool,
}

impl Mapping {
    fn matching(&self, tracks: &Tracks) -> Vec<Option<String>> {
        tracks
            .names()
            .map(|name| {
                self.settings
                    .parameters
                    .iter()
                    .find(|p| p.name == name)
                    .map(|p| p.name.clone())
            })
            .collect()
    }
}

impl Studio {
    pub(super) fn key_undo_notice(&mut self, ctx: &egui::Context) {
        let Some(text) = self.history.removed.clone() else {
            return;
        };
        egui::Area::new(egui::Id::unique("undo_removed_key"))
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0., -36.))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(text);
                        if ui.button("Undo").clicked() {
                            self.restore_edit(true);
                        }
                        if ui.small_button("Dismiss").clicked() {
                            self.history.removed = None;
                        }
                    });
                });
            });
    }
    pub(super) fn restore_edit(&mut self, undo: bool) {
        if let Some(project) = self.history.step(undo, self.history_snapshot()) {
            if let Err(error) = self.apply_project(project) {
                self.project_files.status = error;
            }
            self.mapping = None;
        }
    }

    pub(super) fn history_shortcuts(&mut self, ctx: &egui::Context) {
        if self.mapping.is_some() || ctx.text_edit_focused() {
            return;
        }
        use egui::{Key, Modifiers};
        let command = ctx.input_mut(|input| {
            if input.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                || input.consume_key(Modifiers::COMMAND, Key::Y)
            {
                Some(false)
            } else if input.consume_key(Modifiers::COMMAND, Key::Z) {
                Some(true)
            } else {
                None
            }
        });
        if let Some(undo) = command {
            self.restore_edit(undo);
        }
    }

    pub(super) fn map_current(&mut self) {
        self.timeline.pause();
        let mut map = Mapping {
            settings: self.formula.draft(),
            scene: None,
            targets: vec![],
            replace: false,
        };
        map.targets = map.matching(&self.timeline.tracks);
        self.mapping = Some(map);
    }

    pub(super) fn replace_formula(
        &mut self,
        mut settings: FormulaSettings,
        scene: Option<GalleryChoice>,
    ) {
        if let Err(error) = settings.compile() {
            self.project_files.status = error;
            return;
        }
        self.timeline.pause();
        let map = Mapping {
            settings,
            scene,
            targets: vec![None; self.timeline.tracks.names().count()],
            replace: true,
        };
        if self.timeline.tracks.is_empty() {
            self.apply_mapping(map, Tracks::default());
        } else {
            self.mapping = Some(map);
        }
    }

    fn apply_mapping(&mut self, map: Mapping, tracks: Tracks) {
        self.timeline.tracks = tracks;
        self.timeline.clear_selection();
        if map.replace {
            if let Some(scene) = map.scene {
                self.use_gallery_scene(scene);
            } else {
                self.formula.load(Some(map.settings));
                self.clear_incompatible_captures();
                self.view = View {
                    re: Fixed::zero(),
                    ..View::default()
                };
                self.timeline.preview = false;
                self.reset_pan_sliders();
                self.sync_coordinates_if_clean();
            }
        }
        self.needs_render = true;
    }

    pub(super) fn show_mapping(&mut self, ctx: &egui::Context) {
        let Some(mut map) = self.mapping.take() else {
            return;
        };
        let mut apply = None;
        let mut cancel = false;
        let accent = self.appearance.theme.accent();
        let modal = self.themed_modal(ctx, "remap").show(ctx, |ui| {
            ui.set_width(415.);
            ui.horizontal(|ui| {
                brand_icon(ui, 30.);
                ui.label(
                    RichText::new("Map animation tracks")
                        .heading()
                        .size(19.)
                        .color(accent),
                );
            });
            ui.add_space(7.);
            ui.add(egui::Label::new(&map.settings.recurrence).truncate())
                .on_hover_text(&map.settings.recurrence);
            ui.label("Matching names may have different meanings. Undo restores detached tracks.");
            ui.horizontal(|ui| {
                if ui.button("Keep matching names").clicked() {
                    map.targets = map.matching(&self.timeline.tracks);
                }
                if ui.button("Detach all").clicked() {
                    map.targets.fill(None);
                }
            });
            egui::ScrollArea::vertical()
                .max_height(224.)
                .show(ui, |ui| {
                    for (i, (source, target)) in self
                        .timeline
                        .tracks
                        .names()
                        .zip(&mut map.targets)
                        .enumerate()
                    {
                        ui.horizontal(|ui| {
                            ui.monospace(source);
                            ui.label("→");
                            egui::ComboBox::from_id_salt(("destination", i))
                                .selected_text(target.as_deref().unwrap_or("Detach"))
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(target, None, "Detach");
                                    for p in &map.settings.parameters {
                                        ui.selectable_value(target, Some(p.name.clone()), &p.name);
                                    }
                                });
                        });
                    }
                });
            let mapped = self
                .timeline
                .tracks
                .remapped(&map.targets, &map.settings.parameters);
            if let Err(error) = &mapped {
                ui.colored_label(Color32::LIGHT_RED, *error);
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        mapped.is_ok(),
                        egui::Button::new(
                            RichText::new("Apply mapping")
                                .strong()
                                .color(ui.visuals().window_fill),
                        )
                        .fill(accent),
                    )
                    .clicked()
                {
                    apply = mapped.ok();
                }
                cancel = ui.button("Cancel").clicked();
            });
        });
        if let Some(tracks) = apply {
            self.apply_mapping(map, tracks);
        } else if !cancel && !modal.should_close() {
            self.mapping = Some(map);
        }
    }
}
