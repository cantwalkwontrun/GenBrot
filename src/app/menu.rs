//! Shared command menus. All dimensions are logical points except at the Win32 boundary.
use eframe::egui::{self, Atom, Button, Rect, Response, Stroke, Ui, Vec2, pos2, vec2};

#[derive(Clone, Copy)]
pub(super) enum Mark {
    Folder,
    Save,
    Edit,
    Inspect,
    Themes,
    Timeline,
    Image,
    Video,
    Undo,
    Redo,
    Shuffle,
    Keys,
    Restore,
    History,
    Info,
    Update,
    Compare,
    Crop,
    Help,
    Download,
}
impl Mark {
    pub fn icon(self) -> Atom<'static> {
        self.icon_with_color(None)
    }

    pub fn icon_with_color(self, color: Option<egui::Color32>) -> Atom<'static> {
        Atom::paint(Vec2::splat(17.), move |ui, args| {
            let p = ui.painter();
            let at = |x: f32, y: f32| args.rect.center() + vec2(x, y);
            let ink = Stroke::new(1.45, color.unwrap_or(args.fallback_text_color));
            let line = |pts: &[(f32, f32)]| {
                p.add(egui::Shape::line(
                    pts.iter().map(|&(x, y)| at(x, y)).collect(),
                    ink,
                ));
            };
            let outline = |x, y, w, h| {
                p.rect_stroke(
                    Rect::from_min_size(at(x, y), vec2(w, h)),
                    2,
                    ink,
                    egui::StrokeKind::Middle,
                );
            };
            let dot = |x, y| {
                p.circle_filled(at(x, y), 1.35, ink.color);
            };
            use Mark::*;
            match self {
                Folder => {
                    line(&[
                        (-7., 5.),
                        (-7., -6.),
                        (-2., -6.),
                        (0., -4.),
                        (6., -4.),
                        (6., -1.),
                    ]);
                    line(&[(-7., 5.), (-5., -1.), (8., -1.), (6., 5.), (-7., 5.)]);
                }
                Save => {
                    line(&[
                        (-6., 6.),
                        (-6., -6.),
                        (3., -6.),
                        (6., -3.),
                        (6., 6.),
                        (-6., 6.),
                    ]);
                    line(&[(-3., -6.), (-3., -2.), (2., -2.), (2., -6.)]);
                    outline(-3., 1., 6., 5.);
                }
                Edit => {
                    line(&[
                        (-6., 6.),
                        (-5., 2.),
                        (4., -7.),
                        (7., -4.),
                        (-2., 5.),
                        (-6., 6.),
                    ]);
                    line(&[(1., -4.), (4., -1.)]);
                }
                Inspect => {
                    p.circle_stroke(at(-2., -2.), 5., ink);
                    line(&[(2., 2.), (7., 7.)]);
                }
                Themes => {
                    p.circle_stroke(at(0., 0.), 7., ink);
                    for (x, y) in [(-4., 0.), (-1., -4.), (3., -2.), (2., 3.)] {
                        dot(x, y);
                    }
                }
                Timeline => {
                    for y in [-4., 4.] {
                        line(&[(-7., y), (7., y)]);
                    }
                    line(&[(-1., -7.), (-1., 7.)]);
                    dot(-5., 4.);
                    dot(4., -4.);
                }
                Image => {
                    outline(-7., -6., 14., 12.);
                    dot(-3., -2.);
                    line(&[(-6., 5.), (-2., 1.), (0., 3.), (4., -1.), (7., 2.)]);
                }
                Video => {
                    outline(-7., -5., 9., 10.);
                    line(&[(2., -2.), (7., -5.), (7., 5.), (2., 2.)]);
                }
                Undo | Redo => {
                    let d = if matches!(self, Undo) { 1. } else { -1. };
                    line(&[(-2. * d, -7.), (-6. * d, -3.), (-2. * d, 1.)]);
                    line(&[
                        (-6. * d, -3.),
                        (2. * d, -3.),
                        (5. * d, -1.),
                        (6. * d, 2.),
                        (5. * d, 5.),
                        (2. * d, 6.),
                        (-2. * d, 6.),
                    ]);
                }
                Shuffle => {
                    for d in [-1., 1.] {
                        line(&[(-7., 4. * d), (-4., 4. * d), (3., -4. * d), (7., -4. * d)]);
                        line(&[(4., -7. * d), (7., -4. * d), (4., -d)]);
                    }
                }
                Keys => {
                    line(&[
                        (-7., 0.),
                        (-4., 0.),
                        (0., -5.),
                        (4., 0.),
                        (0., 5.),
                        (-4., 0.),
                    ]);
                    line(&[(4., 0.), (7., 0.)]);
                }
                Restore | History => {
                    p.circle_stroke(at(0., 0.), 6.5, ink);
                    line(&[(0., -4.), (0., 0.), (3., 2.)]);
                    if matches!(self, Restore) {
                        line(&[(-7., -7.), (-7., -2.), (-2., -2.)]);
                    }
                }
                Info | Help => {
                    p.circle_stroke(at(0., 0.), 7., ink);
                    if matches!(self, Info) {
                        dot(0., -3.);
                        line(&[(0., 0.), (0., 4.)]);
                    } else {
                        line(&[(-2., -2.), (-1., -4.), (2., -4.), (2., -1.), (0., 1.)]);
                        dot(0., 4.);
                    }
                }
                Update => {
                    line(&[(0., -6.), (6., -6.), (6., 0.)]);
                    line(&[(6., -6.), (-1., 1.)]);
                    line(&[(-3., -5.), (-6., -5.), (-6., 6.), (5., 6.), (5., 3.)]);
                }
                Compare => {
                    outline(-7., -5., 14., 10.);
                    line(&[(0., -7.), (0., 7.)]);
                }
                Crop => {
                    line(&[(-4., -8.), (-4., 4.), (8., 4.)]);
                    line(&[(-8., -4.), (4., -4.), (4., 8.)]);
                }
                Download => {
                    line(&[(0., -7.), (0., 3.)]);
                    line(&[(-4., -1.), (0., 3.), (4., -1.)]);
                    line(&[(-6., 3.), (-6., 6.), (6., 6.), (6., 3.)]);
                }
            }
        })
    }
    pub fn row(self, label: impl Into<egui::WidgetText>) -> Button<'static> {
        Button::new((self.icon(), label.into(), Atom::grow()))
            .frame_when_inactive(false)
            .min_size(vec2(0., 32.))
    }
    pub fn action(self, ui: &mut Ui, label: &str) -> Response {
        ui.add(
            Button::new((self.icon(), label))
                .frame_when_inactive(false)
                .min_size(vec2(0., 32.)),
        )
    }
}

const GAP: f32 = 12.;
const PAD: f32 = 9.;
#[cfg(windows)]
fn work_area(ctx: &egui::Context, anchor: egui::Pos2) -> Option<Rect> {
    use windows_sys::Win32::{
        Foundation::POINT,
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
    };
    let origin = ctx.input(|i| i.viewport().inner_rect)?.min;
    let scale = ctx.pixels_per_point();
    let point = (origin + anchor.to_vec2()) * scale;
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the monitor handle is borrowed for this query only. info is
    // correctly sized, writable and remains alive for the entire call.
    unsafe {
        let monitor = MonitorFromPoint(
            POINT {
                x: point.x.round() as i32,
                y: point.y.round() as i32,
            },
            MONITOR_DEFAULTTONEAREST,
        );
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return None;
        }
    }
    let w = info.rcWork;
    let local = |x: i32, y: i32| pos2(x as f32 / scale, y as f32 / scale) - origin.to_vec2();
    let rect = Rect::from_min_max(local(w.left, w.top), local(w.right, w.bottom));
    // With auto-hide the shell can report the entire monitor as usable.
    // Allow for a revealed bar on any edge, independent of app zoom.
    let monitor = info.rcMonitor;
    let full = w.left == monitor.left
        && w.top == monitor.top
        && w.right == monitor.right
        && w.bottom == monitor.bottom;
    let native = ctx
        .input(|i| i.viewport().native_pixels_per_point)
        .unwrap_or(scale);
    Some(if full {
        rect.shrink(56. * native / scale)
    } else {
        rect
    })
}

fn placement(bounds: Rect, trigger: Rect, width: f32) -> (Rect, egui::RectAlign, f32) {
    let safe = bounds.shrink(GAP);
    let below = safe.bottom() - trigger.bottom() - 5.;
    let above = trigger.top() - safe.top() - 5.;
    let up = above > below;
    let left = trigger
        .left()
        .clamp(safe.left(), (safe.right() - width).max(safe.left()));
    let (y, alignment, room) = if up {
        (trigger.top() - 5., egui::RectAlign::TOP_START, above)
    } else {
        (trigger.bottom() + 5., egui::RectAlign::BOTTOM_START, below)
    };
    let y = y.clamp(safe.top(), safe.bottom());
    (
        Rect::from_min_size(pos2(left, y), Vec2::ZERO),
        alignment,
        (room.min(safe.height()) - 2. * PAD - 2.).max(1.),
    )
}

pub(super) fn popup(
    ui: &mut Ui,
    mark: Mark,
    label: &str,
    width: f32,
    body: impl FnOnce(&mut Ui),
) -> Response {
    let button = mark.action(ui, label);
    let menu = egui::Popup::menu(&button);
    if !menu.is_open() && !button.clicked() {
        return button;
    }
    let ctx = ui.ctx();
    let screen = ctx.content_rect();
    #[cfg(windows)]
    let screen = work_area(ctx, button.rect.center()).map_or(screen, |work| screen.intersect(work));
    if screen.width() < 60. || screen.height() < 60. {
        return button;
    }
    let width = width.min(screen.width() - 2. * GAP);
    let (anchor, align, height) = placement(screen, button.rect, width);
    let frame = egui::Frame::popup(ui.style())
        .inner_margin(PAD)
        .corner_radius(11)
        .stroke(Stroke::new(
            1.,
            ui.visuals().weak_text_color().gamma_multiply(0.24),
        ));
    menu.anchor(anchor)
        .align(align)
        .align_alternatives(&[])
        .width(width)
        .frame(frame)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(width - 2. * PAD - 2.);
            ui.spacing_mut().item_spacing = vec2(8., 3.);
            ui.spacing_mut().button_padding = vec2(9., 6.);
            let visuals = ui.visuals_mut();
            visuals.widgets.hovered.bg_stroke = Stroke::NONE;
            visuals.widgets.active.bg_stroke = Stroke::NONE;
            egui::ScrollArea::vertical()
                .id_salt("commands")
                .max_height(height)
                .min_scrolled_height(0.)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), body);
                });
        });
    button
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn toolbar_groups_do_not_overlap_at_layout_breakpoints() {
        for width in [850., 1109., 1110., 1440.] {
            let ctx = egui::Context::default();
            super::super::configure_style(&ctx);
            let mut app = super::super::Studio::with_context(&ctx);
            app.coordinate_dirty = true;
            app.project_files.path = Some("A deliberately long project filename.mandelbrot".into());
            let mut draw = || {
                super::super::headless(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 600.))),
                        ..Default::default()
                    },
                    |ui| app.toolbar(ui),
                )
            };
            draw();
            let out = draw();
            let mut last = 0.;
            for label in [
                "Project *",
                "Save",
                "Edit",
                "Inspect",
                "Themes",
                "Timeline",
                "PNG",
                "Export video",
            ] {
                let r = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.job.text == label => {
                            Some(t.visual_bounding_rect())
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("Missing {label} at {width}"));
                assert!(
                    r.left() > last + 16. && r.right() < width,
                    "{label} at {width}: {r:?} after {last}"
                );
                last = r.right();
            }
        }
    }

    #[test]
    fn placement_respects_all_four_work_area_edges() {
        for safe in [
            Rect::from_min_max(pos2(0., 0.), pos2(850., 520.)),
            Rect::from_min_max(pos2(0., 66.), pos2(850., 600.)),
            Rect::from_min_max(pos2(80., 0.), pos2(850., 600.)),
            Rect::from_min_max(pos2(0., 0.), pos2(726., 600.)),
        ] {
            for x in [16., 320., 780.] {
                for y in [22., 280., 535.] {
                    let trigger = Rect::from_min_size(pos2(x, y), vec2(62., 32.));
                    let (origin, align, h) = placement(safe, trigger, 342.);
                    let top = if align == egui::RectAlign::TOP_START {
                        origin.top() - h - 20.
                    } else {
                        origin.top()
                    };
                    let actual = Rect::from_min_size(pos2(origin.left(), top), vec2(342., h + 20.));
                    assert!(
                        safe.shrink(GAP).contains_rect(actual),
                        "{safe:?} {trigger:?} {actual:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn tall_popup_scrolls_to_last_command_inside_clearance() {
        let ctx = egui::Context::default();
        super::super::configure_style(&ctx);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(850., 600.));
        let draw = |events| {
            let mut button = Rect::NOTHING;
            let mut bottom = Rect::NOTHING;
            let mut clip = Rect::NOTHING;
            super::super::headless(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    button = popup(ui, Mark::Folder, "Long menu", 342., |ui| {
                        clip = ui.clip_rect();
                        for i in 0..40 {
                            bottom = ui.add(Mark::Image.row(format!("Item {i}"))).rect;
                        }
                    })
                    .rect;
                },
            );
            (button, bottom, clip)
        };
        let pos = draw(vec![]).0.center();
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        draw(vec![
            egui::Event::PointerMoved(pos),
            press(true),
            press(false),
        ]);
        draw(vec![]);
        let (_, last, clip) = draw(vec![]);
        assert!(clip.is_positive() && clip.bottom() <= screen.bottom() - GAP);
        assert!(last.top() > clip.bottom());
        draw(vec![
            egui::Event::PointerMoved(pos2(last.center().x, clip.center().y)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                source: egui::MouseWheelSource::Unknown,
                delta: vec2(0., -2500.),
                modifiers: Default::default(),
                phase: egui::TouchPhase::Move,
            },
        ]);
        let mut bottom = last;
        for _ in 0..30 {
            bottom = draw(vec![]).1;
        }
        assert!(clip.contains(bottom.center()), "{clip:?} {bottom:?}");
    }
}
