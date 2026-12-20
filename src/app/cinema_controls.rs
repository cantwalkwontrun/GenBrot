use super::{Studio, icons::Icon, timeline_editor::TimelineEditor};
use crate::cinema::{AXES, CHANNELS, Camera, Effects, Keys, LOOKS, MAX_KEYS};
use crate::timeline::Timing;
use eframe::egui::{self, Ui};
use std::time::{SystemTime, UNIX_EPOCH};

// Stable preference bits. Locks never enter the project or render manifest.
const MIX: usize = 8;
const HOLD: usize = 9;
const LEVEL: usize = 10;
const WEIGHT: usize = LEVEL + CHANNELS.len();
const CAMERA_MASK: u64 = (1 << MIX) - 1;
const FX_MASK: u64 = ((1 << (WEIGHT + LOOKS.len())) - 1) ^ CAMERA_MASK;

struct Roll(u64);
impl Roll {
    fn new() -> Self {
        Self(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64,
        )
    }
    fn unit(&mut self) -> f32 {
        super::gallery::random_unit(&mut self.0) as f32
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
    fn axis(&mut self, i: usize) -> f32 {
        let (lo, hi) = [
            (-165., 165.),
            (-42., 42.),
            (0.78, 1.7),
            (8., 95.),
            (4., 32.),
            (0.05, 0.48),
            (1., 4.),
            (-2., 2.),
        ][i];
        let value = self.range(lo, hi);
        if i >= 6 { value.round() } else { value }
    }
    fn camera(&mut self, c: &mut Camera, locks: u64) {
        for (i, value) in c
            .axes
            .iter_mut()
            .enumerate()
            .take(if c.animate { 8 } else { 3 })
        {
            if locks & (1 << i) == 0 {
                *value = self.axis(i)
            }
        }
    }
    fn effects(&mut self, fx: &mut Effects, locks: u64) {
        let free = |i: usize| locks & (1 << i) == 0;
        let before = fx.base();
        let old_weights = fx.weights;
        let old_hold = fx.hold;
        if free(MIX) {
            fx.mix = self.range(0.52, 1.)
        }
        if free(HOLD) {
            fx.hold = self.range(1., 6.).round() as u32
        }
        for (i, value) in fx.weights.iter_mut().enumerate() {
            if *value > 0. && free(WEIGHT + i) {
                *value = self.range(0.15, 1.)
            }
        }
        for (i, value) in fx.levels.iter_mut().enumerate() {
            if free(LEVEL + i) {
                *value = self.unit().powi(3) * 0.76;
                fx.manual &= !(1 << i);
                fx.held[i] = None;
            }
        }
        // Changing a look can indirectly alter a locked channel. Pin its previous
        // effective value only if the new stack would actually change it.
        let after = fx.base();
        for i in 0..CHANNELS.len() {
            if !free(LEVEL + i) && after[i] != before[i] {
                fx.held[i] = Some(before[i]);
            }
        }
        if fx.base() != before || fx.weights != old_weights || fx.hold != old_hold {
            fx.enabled = true;
        }
    }
}
fn group(ui: &mut Ui, locks: &mut u64, mask: u64, label: &str) -> bool {
    let roll = ui
        .add_sized([ui.available_width(), 27.], egui::Button::new(label))
        .on_hover_text("Roll unlocked settings. Use Undo to return to the previous result.")
        .clicked();
    ui.horizontal(|ui| {
        if ui.button("Lock all").clicked() {
            *locks |= mask
        }
        if ui.button("Unlock all").clicked() {
            *locks &= !mask
        }
        ui.weak(format!("{} locked", (*locks & mask).count_ones()));
    });
    roll
}
fn control(
    ui: &mut Ui,
    locks: &mut u64,
    id: usize,
    name: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    roll: impl FnOnce(&mut Roll) -> f32,
) -> bool {
    ui.push_id(id, |ui| {
        let integer = id == HOLD || id == 6 || id == 7;
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label(name);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let button = |ui: &mut Ui, icon: Icon| {
                    let (id, rect) = ui.allocate_space(egui::vec2(23., 23.));
                    icon.button(ui, rect, id).clicked()
                };
                if button(ui, Icon::Lock(*locks & (1 << id) != 0)) {
                    *locks ^= 1 << id;
                }
                if button(ui, Icon::Die) {
                    *value = roll(&mut Roll::new());
                    changed = true;
                }
                changed |= ui
                    .add(
                        egui::DragValue::new(value)
                            .range(range.clone())
                            .speed((range.end() - range.start()) / 250.)
                            .max_decimals(if integer { 0 } else { 3 }),
                    )
                    .changed();
            });
        });
        ui.spacing_mut().slider_width = ui.available_width() - 4.;
        changed |= ui
            .add(
                egui::Slider::new(value, range)
                    .show_value(false)
                    .max_decimals(if integer { 0 } else { 3 })
                    .clamping(egui::SliderClamping::Edits),
            )
            .changed();
        if integer {
            *value = value.round();
        }
        changed
    })
    .inner
}

// A stored key is edited in place, independently of the live slider bank.
// Match exact timestamps first, then occupied output slots after retiming.
fn occupied<const N: usize>(
    keys: &Keys<N>,
    at: crate::timeline::Position,
    timing: Timing,
) -> Option<usize> {
    keys.binary_search_by_key(&at, |k| k.0).ok().or_else(|| {
        keys.iter()
            .position(|k| timing.frame(k.0) == timing.frame(at))
    })
}
fn track<const N: usize>(
    ui: &mut Ui,
    timeline: &mut TimelineEditor,
    timing: Timing,
    keys: &mut Keys<N>,
    recorded: &mut bool,
    values: [f32; N],
    sampled: [f32; N],
) -> (bool, Option<[f32; N]>) {
    let track_name = if N == 3 { "Camera" } else { "Effects" };
    let at = timeline.preview_position(timing);
    let mut selected = occupied(keys, timeline.position, timing);
    let collisions: Vec<_> = keys
        .iter()
        .enumerate()
        .filter(|(_, k)| timing.frame(k.0) == timing.frame(at))
        .collect();
    if collisions.len() > 1 {
        selected = keys.binary_search_by_key(&timeline.position, |k| k.0).ok();
    }
    let mut seek = None;
    let mut load = None;
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        if ui.button("Open timeline").clicked() {
            seek = Some(timeline.position)
        }
        ui.weak(format!(
            "Frame {} · {} keys",
            timing.frame(at) + 1,
            keys.len()
        ));
    });
    if collisions.len() > 1 {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            "Choose which key to edit on this frame",
        );
        for (i, (p, values)) in &collisions {
            let label = format!(
                "Key {} · {:.6} s · {:.4}% · {:.2}",
                i + 1,
                timing.seconds_at(*p),
                p.fraction() * 100.,
                values[0]
            );
            if ui.selectable_label(selected == Some(*i), label).clicked() {
                seek = Some(*p);
            }
        }
    }
    if collisions.is_empty() {
        ui.add_enabled_ui(keys.len() < MAX_KEYS, |ui| {
            let valid = sampled.iter().enumerate().all(|(j, v)| {
                let (_, lo, hi) = if N == 3 { AXES[j] } else { ("", 0., 1.) };
                (lo..=hi).contains(v)
            });
            let insert = *recorded && !keys.is_empty() && {
                let button = ui
                    .add_enabled(valid, egui::Button::new("Insert current pose"))
                    .on_disabled_hover_text("This pose is outside the slider limits.")
                    .on_hover_text(
                        "Sample the interpolated track at this frame before camera automation.",
                    );
                if button.is_pointer_button_down_on() {
                    timeline.pause();
                }
                button.clicked()
            };
            let live = ui
                .button("Key live sliders")
                .on_hover_text("Capture all manual sliders at this source frame.");
            if live.is_pointer_button_down_on() {
                timeline.pause();
            }
            if insert || live.clicked() {
                keys.insert(
                    keys.partition_point(|k| k.0 < at),
                    (at, if insert { sampled } else { values }),
                );
                *recorded = true;
                seek = Some(at);
            }
        });
    }
    if !keys.is_empty() {
        ui.checkbox(recorded, "Use keys in playback and export");
        ui.horizontal_wrapped(|ui| {
            for (i, (p, _)) in keys.iter().enumerate() {
                let collision = |j: usize| {
                    keys.get(j)
                        .is_some_and(|k| timing.frame(k.0) == timing.frame(*p))
                };
                let clash = (i > 0 && collision(i - 1)) || collision(i + 1);
                let label = if clash {
                    format!("{} · {:.4}%", timing.frame(*p) + 1, p.fraction() * 100.)
                } else {
                    format!("{}", timing.frame(*p) + 1)
                };
                if ui
                    .selectable_label(selected == Some(i), label)
                    .on_hover_text(format!(
                        "Go to key {} at {:.6} s",
                        i + 1,
                        timing.seconds_at(*p)
                    ))
                    .clicked()
                {
                    seek = Some(*p);
                }
            }
        });
        if keys
            .windows(2)
            .any(|k| timing.frame(k[0].0) == timing.frame(k[1].0))
        {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Keys share a frame. Select one and move it or increase FPS.",
            );
        }
    }
    if let Some(i) = selected {
        let (p, key) = keys[i];
        ui.push_id(track_name, |ui| {
            let mut remove = false;
            ui.small(format!(
                "{track_name} key {} · {:.6} s · {:.4}%",
                i + 1,
                timing.seconds_at(p),
                p.fraction() * 100.
            ));
            ui.push_id(p.offset_from(crate::timeline::Position::START), |ui| {
                ui.horizontal_wrapped(|ui| {
                    let load_button = ui.button("Load key").on_hover_text(
                        "Copy this key to the live sliders without replacing any stored keys.",
                    );
                    let delete = ui.button("Remove key");
                    if load_button.is_pointer_button_down_on() || delete.is_pointer_button_down_on()
                    {
                        timeline.pause();
                    }
                    if load_button.clicked() {
                        load = Some(key);
                    }
                    remove = delete.clicked();
                })
            });
            if remove {
                keys.remove(i);
                if keys.is_empty() {
                    *recorded = false;
                }
            } else {
                ui.horizontal(|ui| {
                    let mut n = timing.frame(p) + 1;
                    ui.label("Move to frame");
                    let retime = ui.add(egui::DragValue::new(&mut n).range(1..=timing.frames()));
                    if retime.is_pointer_button_down_on() {
                        timeline.pause();
                    }
                    if super::navigation::frame_drag(
                        &retime,
                        timing.frame(p) + 1,
                        &mut n,
                        timing.frames(),
                    ) {
                        let next = timing.position(n - 1);
                        if !keys
                            .iter()
                            .enumerate()
                            .any(|(j, k)| i != j && timing.frame(k.0) == n - 1)
                        {
                            keys[i].0 = next;
                            keys.sort_by_key(|k| k.0);
                            seek = Some(next);
                        } else {
                            ui.colored_label(ui.visuals().warn_fg_color, "Occupied");
                        }
                    }
                });
                if seek.is_none() {
                    let changed = values.iter().zip(key).filter(|(a, b)| **a != *b).count();
                    ui.small(format!("{changed} values differ from the live sliders."));
                    ui.collapsing("Edit selected key", |ui| {
                        ui.small("Only the field you change is written to this key.");
                        for (j, value) in keys[i].1.iter_mut().enumerate() {
                            let (label, min, max) = if N == 3 {
                                AXES[j]
                            } else {
                                (CHANNELS.get(j).copied().unwrap_or("Mix"), 0., 1.)
                            };
                            ui.horizontal(|ui| {
                                ui.label(label);
                                if *value != values[j]
                                    && ui
                                        .small_button("Use live")
                                        .on_hover_text(format!(
                                            "Copy {label} only ({:.3})",
                                            values[j]
                                        ))
                                        .clicked()
                                {
                                    *value = values[j];
                                }
                            });
                            ui.spacing_mut().slider_width = (ui.available_width() - 68.).max(60.);
                            ui.add(
                                egui::Slider::new(value, min..=max)
                                    .max_decimals(3)
                                    .clamping(egui::SliderClamping::Edits),
                            );
                        }
                    });
                    if key != keys[i].1 {
                        seek = Some(p);
                    }
                }
            }
        });
        if ui.input(|i| i.pointer.any_pressed()) && ui.ui_contains_pointer() {
            timeline.pause();
        }
    }
    if let Some(p) = seek {
        timeline.seek_cinema(p, timing);
    }
    (seek.is_some(), load)
}

impl Studio {
    pub(super) fn randomise_both(&mut self) {
        let mut roll = Roll::new();
        roll.camera(&mut self.colours.camera, self.appearance.locks);
        roll.effects(&mut self.colours.effects, self.appearance.locks);
        self.fit_automation();
        self.stop_navigation();
        self.needs_render = true;
    }
    pub(super) fn camera_controls(&mut self, ui: &mut Ui) {
        egui::CollapsingHeader::new("Camera · advanced").show(ui, |ui| {
            let timing = self.video_timing();
            if self.timeline.preview {
                ui.small(
                    if self.colours.camera.recorded && !self.colours.camera.keys.is_empty() {
                        "Camera keys override the manual lens. Edit the selected key below."
                    } else {
                        "Preview includes the video camera move."
                    },
                );
                if ui.small_button("Back to live lens").clicked() {
                    self.timeline.close();
                    self.needs_render = true;
                }
            }
            ui.strong("Manual lens");
            let c = &mut self.colours.camera;
            let before = c.clone();
            let locks = &mut self.appearance.locks;
            if group(ui, locks, CAMERA_MASK, "Randomise camera") {
                Roll::new().camera(c, *locks)
            }
            let axes =
                |ui: &mut Ui, c: &mut Camera, locks: &mut u64, indices: std::ops::Range<usize>| {
                    for i in indices {
                        let (label, lo, hi) = AXES[i];
                        control(ui, locks, i, label, &mut c.axes[i], lo..=hi, |r| r.axis(i));
                    }
                };
            axes(ui, c, locks, 0..3);
            if ui.button("Reset manual lens").clicked() {
                c.axes[..3].copy_from_slice(&Camera::default().base());
            }
            ui.checkbox(&mut c.animate, "Automate camera")
                .on_hover_text(
                    "Loop around the fractal during timeline playback and video export.",
                );
            if c.animate {
                axes(ui, c, locks, 3..8);
                ui.small("Negative turns reverse the spin. Push zooms in and returns each cycle.");
            }
            ui.checkbox(&mut c.shortest, "Shortest rotation between keys")
                .on_hover_text(
                    "Cross the ±180° seam by the shorter arc. Use Full turns for deliberate spins.",
                );
            let values = c.base();
            let mut sampled = c.key_pose(self.timeline.preview_position(timing));
            // The shortest arc can pass through e.g. 185°. Store it in slider range.
            if sampled[0].abs() > 180. {
                sampled[0] = (sampled[0] + 180.).rem_euclid(360.) - 180.;
            }
            let (seek, load) = track(
                ui,
                &mut self.timeline,
                timing,
                &mut c.keys,
                &mut c.recorded,
                values,
                sampled,
            );
            if let Some(key) = load {
                c.axes[..3].copy_from_slice(&key);
            }
            if self.timeline.preview {
                let [a, t, z] = c.timed_pose(
                    self.timeline.preview_position(timing),
                    timing,
                    self.video_options.ping_pong,
                );
                ui.colored_label(
                    self.appearance.theme.accent(),
                    format!("Preview   {a:.1}°   ·   tilt {t:.1}°   ·   {z:.2}×"),
                );
            }
            if *c != before || seek {
                if c.animate && (!before.animate || c.axes[3..]!=before.axes[3..]) {self.fit_automation();}
                self.needs_render = true;
                self.stop_navigation();
            }
            if !self.timeline.preview {
                let [x,y]=self.pan_offsets();
                ui.small(format!("Pan  X {x:+.3}   Y {y:+.3}")).on_hover_text("Live camera offset in view heights. Pan in Explore or drag the image. Captured endpoints stay pinned.");
            }
        });
    }
    pub(super) fn effects_controls(&mut self, ui: &mut Ui) {
        egui::CollapsingHeader::new("Effects").show(ui, |ui| {
            let timing = self.video_timing();
            let fx = &mut self.colours.effects;
            let before = fx.clone();
            let locks = &mut self.appearance.locks;

            ui.checkbox(&mut fx.enabled, "Enable effects  ·  Ctrl+E");
            if group(ui, locks, FX_MASK, "Randomise effects") {
                Roll::new().effects(fx, *locks)
            }
            if control(ui, locks, MIX, "Mix", &mut fx.mix, 0.0..=1., |r| {
                r.range(0.2, 1.)
            }) {
                fx.enabled = true;
            }
            ui.separator();
            ui.strong("Layer looks");


            ui.columns(2, |cols| {
                for (i, (name, _)) in LOOKS.iter().enumerate() {
                    let weight = &mut fx.weights[i];
                    let col = &mut cols[i % 2];
                    if col
                        .add_sized(
                            [col.available_width(), 26.],
                            egui::Button::selectable(*weight > 0., (*name, egui::Atom::grow())),
                        )
                        .clicked()
                    {
                        *weight = if *weight > 0. { 0. } else { 1. };
                        fx.enabled = true;
                    }
                }
            });
            for (i, (name, _)) in LOOKS.iter().enumerate() {
                let before=fx.base();
                let mut rolled=false;
                if fx.weights[i] > 0.
                    && control(
                        ui,
                        locks,
                        WEIGHT + i,
                        name,
                        &mut fx.weights[i],
                        0.0..=1.,
                        |r| {rolled=true; r.range(0.1, 1.)},
                    )
                {
                    fx.enabled = true;
                }
                if rolled {
                    let after=fx.base();
                    for (j,value) in before.iter().take(CHANNELS.len()).enumerate() {
                        if *locks & (1<<(LEVEL+j)) != 0 && *value!=after[j] {fx.held[j]=Some(*value);}
                    }
                }
            }
            let held=fx.held.iter().flatten().count();
            if held>0 {
                ui.horizontal_wrapped(|ui|{
                    ui.label(format!("{held} held levels")).on_hover_text("Holds save an exact effect level with the project. Locks protect sliders during randomisation on this computer.");
                    if ui.small_button("Release holds").clicked(){fx.held.fill(None);}
                });
            }
            ui.horizontal(|ui| {
                if ui
                    .button("Use look values")
                    .on_hover_text(
                        "Clear manual and randomised levels, retaining the selected looks.",
                    )
                    .clicked()
                {
                    fx.manual = 0;
                    fx.held.fill(None);
                    fx.levels.fill(0.);
                }
                if ui
                    .button("Clear all")
                    .on_hover_text("Remove all looks and bypass effects. Keep animation keys.")
                    .clicked()
                {
                    fx.manual = 0;
                    fx.held.fill(None);
                    fx.levels.fill(0.);
                    fx.weights.fill(0.);
                    fx.enabled = false;
                    fx.recorded = false;
                }
            });
            ui.collapsing("Individual effects", |ui| {
                ui.small("Editing a level overrides the looks for that channel.");
                let mut levels = fx.base();
                for (i, name) in CHANNELS.iter().enumerate() {
                    if control(ui, locks, LEVEL + i, name, &mut levels[i], 0.0..=1., |r| {
                        r.unit()
                    }) {
                        fx.manual |= 1 << i;
                        fx.held[i] = None;
                        fx.levels[i] = levels[i];
                        fx.enabled = true;
                    }
                    if fx.manual & (1 << i) != 0 || fx.held[i].is_some() || fx.levels[i] != 0. {
                        ui.horizontal(|ui| {
                            if fx.held[i].is_some() && ui.small_button("Release hold").clicked(){fx.held[i]=None;}
                            ui.weak(if fx.manual & (1 << i) != 0 {
                                "Manual"
                            } else if fx.held[i].is_some() {
                                "Held"
                            } else {
                                "Randomised"
                            });
                            if ui.small_button("Use look value").clicked() {
                                fx.manual &= !(1 << i);
                                fx.levels[i] = 0.;
                                fx.held[i] = None;
                            }
                        });
                    }
                    if i == 5 {
                        let mut hold = fx.hold as f32;
                        if control(
                            ui,
                            locks,
                            HOLD,
                            "Grain hold (frames)",
                            &mut hold,
                            1.0..=60.,
                            |r| r.range(1., 12.).round(),
                        ) {
                            fx.hold = hold as u32;
                            fx.enabled = true;
                        }
                    }
                }
            });
            let values = fx.base();
            let sampled =
                crate::cinema::sample(&fx.keys, self.timeline.preview_position(timing), values);
            let (seek, load) = track(
                ui,
                &mut self.timeline,
                timing,
                &mut fx.keys,
                &mut fx.recorded,
                values,
                sampled,
            );
            self.needs_render |= seek;
            if let Some(key) = load {
                fx.levels.copy_from_slice(&key[..15]);
                fx.mix = key[15];
                fx.manual = 32767;
                fx.held.fill(None);
            }
            self.needs_colour |= *fx != before;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn group_rolls_keep_locked_channels_even_under_a_changing_look() {
        let mut fx = Effects {
            mix: 0.64,
            hold: 20,
            ..Default::default()
        };
        fx.weights[0] = 0.74;
        fx.weights[3] = 0.43;
        let mut cam = Camera {
            animate: true,
            ..Default::default()
        };
        let mut rng = Roll(567);
        let old = fx.clone();
        rng.effects(&mut fx, FX_MASK);
        assert_eq!(fx, old);
        let locks = (1 << MIX) | (1 << HOLD) | (1 << LEVEL) | (1 << (WEIGHT + 3)) | 1;
        let start = cam.clone();
        for _ in 0..100 {
            rng.camera(&mut cam, locks);
            rng.effects(&mut fx, locks);
            assert_eq!(fx.mix, old.mix);
            assert_eq!(fx.hold, old.hold);
            assert_eq!(fx.base()[0], old.base()[0]);
            assert_eq!(fx.weights[3], old.weights[3]);
            assert_eq!(cam.axes[0], start.axes[0]);
            assert!(cam.valid() && fx.valid());
        }
        assert_ne!(fx.weights[0], old.weights[0]);
        assert_ne!(start.axes[1], cam.axes[1]);
        assert!(fx.enabled);
    }
    #[test]
    fn undo_restores_both_panels_and_keeps_preferences() {
        let ctx = egui::Context::default();
        let mut app = Studio::with_context(&ctx);
        app.appearance.locks = 1 << MIX;
        let initial = app.project_snapshot();
        app.randomise_both();
        let changed = app.project_snapshot();
        assert!(initial != changed);
        app.history.observe(initial.clone(), &changed, false);
        app.restore_edit(true);
        assert_eq!(app.colours, initial.scene.colours);
        app.restore_edit(false);
        assert_eq!(app.colours, changed.scene.colours);
        assert_eq!(app.appearance.locks, 1 << MIX);
    }
    #[test]
    fn per_control_die_can_override_a_persistent_lock() {
        let ctx = egui::Context::default();
        let mut locks = 0;
        let mut value = 0.25;
        let mut draw = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(260., 100.),
                )),
                events,
                ..Default::default()
            };
            let output = crate::app::headless(&ctx, input, |ui| {
                control(ui, &mut locks, MIX, "Mix", &mut value, 0.0..=1., |_| 0.75);
            });
            (output, locks, value)
        };
        let output = draw(vec![]).0;
        let mut icons: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.rect.size() == egui::vec2(23., 23.) => {
                    Some(r.rect.center())
                }
                _ => None,
            })
            .collect();
        icons.sort_by(|a, b| a.x.total_cmp(&b.x));
        icons.dedup();
        assert_eq!(icons.len(), 2);
        let click = |pos| {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), button(true), button(false)]
        };
        let (_, saved, v) = draw(click(icons[1]));
        assert_eq!(saved, 1 << MIX);
        assert_eq!(v, 0.25);
        let (_, saved, v) = draw(click(icons[0]));
        assert_eq!(saved, 1 << MIX);
        assert_eq!(v, 0.75);
    }
}

#[cfg(test)]
mod key_tests {
    use super::*;
    use crate::app::headless;
    use crate::timeline::Position;

    fn click(output: &egui::FullOutput, label: &str) -> Vec<egui::Event> {
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text == label => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()).center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("No {label} button"));
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        vec![egui::Event::PointerMoved(pos), button(true), button(false)]
    }
    #[test]
    fn rolling_soft_film_preserves_scanline_hold() {
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|s| s.animation_time = 0.);
        let mut s = Studio::with_context(&ctx);
        s.colours.effects.weights[0] = 1.;
        s.colours.effects.weights[3] = 1.;
        s.appearance.locks = 1 << LEVEL;
        Roll(32).effects(&mut s.colours.effects, s.appearance.locks);
        let initial = s.colours.effects.clone();
        let mut draw = |events| {
            headless(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(280., 1300.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| s.effects_controls(ui),
            )
        };
        let f = draw(vec![]);
        draw(click(&f, "Effects"));
        let f = draw(vec![]);
        let top = f
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text == "Soft film" => Some(t.pos.y),
                _ => None,
            })
            .max_by(|a, b| a.total_cmp(b))
            .unwrap();
        let pos = f
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Rect(r)
                    if r.rect.size() == egui::vec2(23., 23.)
                        && (r.rect.center().y - top).abs() < 17. =>
                {
                    Some(r.rect.center())
                }
                _ => None,
            })
            .min_by(|a, b| a.x.total_cmp(&b.x))
            .unwrap();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(vec![
            egui::Event::PointerMoved(pos),
            button(true),
            button(false),
        ]);
        let now = &s.colours.effects;

        assert_eq!(now.base()[0], initial.base()[0]);
        assert_eq!(now.held[0], initial.held[0]);
    }
    #[test]
    fn restored_holds_are_releasable_without_any_lock() {
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|s| s.animation_time = 0.);
        let mut s = Studio::with_context(&ctx);
        s.colours.effects.held[0] = Some(0.65);
        s.appearance.locks = 0;
        let mut draw = |events| {
            headless(
                &ctx,
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| s.effects_controls(ui),
            )
        };
        let f = draw(vec![]);
        draw(click(&f, "Effects"));
        let f = draw(vec![]);
        draw(click(&f, "Release holds"));
        assert!(s.colours.effects.held[0].is_none());
    }
    #[test]
    fn insert_interpolated_camera_key_samples_before_spin_and_keeps_direction() {
        let ctx = egui::Context::default();
        let timing = Timing {
            fps: 5,
            seconds: 1.,
        };
        let mut t = TimelineEditor::default();
        t.position = timing.position(2);
        let mut c = Camera {
            recorded: true,
            shortest: true,
            animate: true,
            keys: vec![
                (Position::START, [0., 0., 1.]),
                (Position::END, [180., 30., 3.]),
            ],
            ..Default::default()
        };
        c.axes[7] = 1.;
        let before = c.timed_pose(t.position, timing, false);
        let mut draw = |events| {
            headless(
                &ctx,
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let sampled = c.key_pose(t.preview_position(timing));
                    let live = c.base();
                    track(
                        ui,
                        &mut t,
                        timing,
                        &mut c.keys,
                        &mut c.recorded,
                        live,
                        sampled,
                    );
                },
            )
        };
        let out = draw(vec![]);
        draw(click(&out, "Insert current pose"));
        assert_eq!(c.keys[1].1, [90., 15., 2.]);
        assert_eq!(c.timed_pose(t.position, timing, false), before);
        c.keys.remove(1);
        c.keys[1].1[0] = -180.;
        assert_eq!(c.key_pose(t.position)[0], -90.);
    }
    #[test]
    fn seek_preserves_repeat_and_reverse_leg() {
        let opts = crate::video::VideoOptions {
            fps: 4,
            seconds: 1.,
            ping_pong: true,
            repeat_count: 3,
            ..Default::default()
        };
        let timing = opts.timing();
        let mut t = TimelineEditor::default();
        t.set_repeats(&opts);
        t.position = timing.position(2);
        t.restore_repeat_frame(timing, Some(10));
        t.seek_cinema(timing.position(1), timing);
        assert_eq!(t.output_frame(timing), 11);
        t.seek_cinema(Position::START, timing);
        assert_eq!(t.output_frame(timing), 12);
    }

    #[test]
    fn retiming_does_not_create_a_second_key_on_an_occupied_frame() {
        let old = Timing {
            fps: 30,
            seconds: 1.,
        };
        let now = Timing {
            fps: 10,
            seconds: 1.,
        };
        let mut keys = vec![(old.position(1), [0.; 3]), (old.position(2), [0.5; 3])];
        let mut t = TimelineEditor::default();
        t.position = keys[1].0;
        t.retime(now);
        assert_eq!(occupied(&keys, t.position, now), Some(1));
        keys.push((now.position(1), [0.2; 3]));
        let ctx = egui::Context::default();
        let mut active = true;
        let frame = headless(&ctx, Default::default(), |ui| {
            track(ui, &mut t, now, &mut keys, &mut active, [1.; 3], [1.; 3]);
        });
        assert!(frame.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.job.text.contains("share a frame"))));
        assert!(!frame.shapes.iter().any(
            |s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.job.text=="Key live sliders")
        ));
    }
    #[test]
    fn key_capture_preserves_the_reverse_repeat_position() {
        let opts = crate::video::VideoOptions {
            fps: 4,
            seconds: 1.,
            repeat_count: 3,
            ping_pong: true,
            ..Default::default()
        };
        let timing = opts.timing();
        let mut t = TimelineEditor::default();
        t.set_repeats(&opts);
        t.position = timing.position(2);
        t.restore_repeat_frame(timing, Some(10));
        let mut keys = vec![];
        let mut recorded = false;
        let ctx = egui::Context::default();
        let mut draw = |events| {
            headless(
                &ctx,
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    track(
                        ui,
                        &mut t,
                        timing,
                        &mut keys,
                        &mut recorded,
                        [1.; 3],
                        [1.; 3],
                    );
                },
            )
        };
        let out = draw(vec![]);
        draw(click(&out, "Key live sliders"));
        assert_eq!(keys.len(), 1);
        assert_eq!(t.output_frame(timing), 10);
    }
    #[test]
    fn applying_one_camera_field_preserves_other_key_values() {
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.);
        let mut t = TimelineEditor::default();
        let mut keys = vec![
            (Position::START, [1., 2., 1.]),
            (Position::END, [102., 26., 2.]),
        ];
        let now = Timing {
            fps: 30,
            seconds: 1.,
        };
        let mut active = true;
        let mut load = None;
        let mut draw = |events| {
            headless(
                &ctx,
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let (_, value) = track(
                        ui,
                        &mut t,
                        now,
                        &mut keys,
                        &mut active,
                        [7., 26., 2.],
                        [1.; 3],
                    );
                    if value.is_some() {
                        load = value;
                    }
                },
            )
        };
        let frame = draw(vec![]);
        draw(click(&frame, "Load key"));
        let frame = draw(vec![]);
        draw(click(&frame, "Edit selected key"));
        let frame = draw(vec![]);
        draw(click(&frame, "Use live"));
        assert_eq!(load, Some([1., 2., 1.]));
        assert_eq!(keys[0].1, [7., 2., 1.]);
        assert_eq!(keys[1].1, [102., 26., 2.]);
    }
    #[test]
    fn rolling_a_look_does_not_convert_locks_to_manual_channels() {
        let mut fx = Effects::default();
        fx.weights[0] = 1.;
        Roll(32).effects(&mut fx, 1 << LEVEL);
        assert_eq!(fx.base()[0], 0.65);
        assert_eq!(fx.manual, 0);
        fx.held.fill(None);
        fx.weights[0] = 0.;
        assert_eq!(fx.base()[0], 0.);
    }
}

#[cfg(test)]
mod preview5_ui {
    use super::*;
    use crate::app::{Studio, headless};

    fn click_effects(ctx: &egui::Context, studio: &mut Studio, label: &str) {
        let mut draw = |events| {
            headless(
                ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400., 1600.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| studio.effects_controls(ui),
            )
        };
        let frame = draw(vec![]);
        let pos = frame
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text == label => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()).center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing control {label}"));
        let button = |pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Default::default(),
        };
        draw(vec![
            egui::Event::PointerMoved(pos),
            button(true),
            button(false),
        ]);
    }

    #[test]
    fn unlocking_local_preference_preserves_restored_project_hold() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.);
        s.colours.effects.enabled = true;
        s.colours.effects.held[0] = Some(0.65);
        s.appearance.locks = 1 << LEVEL;
        click_effects(&ctx, &mut s, "Effects");
        click_effects(&ctx, &mut s, "Unlock all");
        assert_eq!(s.appearance.locks, 0);
        assert_eq!(s.colours.effects.held[0], Some(0.65));
    }

    #[test]
    fn local_randomisation_locks_do_not_disable_manual_look_selection() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.);
        click_effects(&ctx, &mut s, "Effects");
        click_effects(&ctx, &mut s, "Lock all");
        click_effects(&ctx, &mut s, "CRT monitor");
        assert_eq!(s.colours.effects.weights[0], 1.);
        assert_eq!(s.colours.effects.base()[0], 0.65);
    }

    #[test]
    fn randomising_just_grain_hold_enables_existing_grain_like_its_die() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        s.colours.effects.levels[5] = 0.5;
        s.colours.effects.hold = 60;
        s.colours.effects.enabled = false;
        s.appearance.locks = ((1u64 << 37) - 1) ^ (1 << HOLD);
        s.randomise_both();
        assert_ne!(s.colours.effects.hold, 60);
        assert!(s.colours.effects.enabled);
    }
}

#[cfg(test)]
mod test_effects;
