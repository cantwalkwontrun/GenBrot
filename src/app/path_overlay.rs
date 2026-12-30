use super::*;
use egui::{Pos2, Rect, pos2, vec2};

#[derive(Default)]
pub(super) struct Overlay {
    pub open: bool,
    drag: Option<PathDrag>,
    blocked: Option<bool>,
    pointer: [Option<Pos2>; 2],
}

struct PathDrag {
    base: View,
    height: f32,
    original: [Option<View>; 2],
    path: [View; 2],
    offset: Vec2,
    displacement: Vec2,
}
impl Overlay {
    pub fn cancel(&mut self) {
        self.drag = None;
        self.pointer = [None; 2];
        self.blocked = None;
    }
}

fn projected(base: &View, view: &View, rect: Rect) -> [f64; 2] {
    let [x, y] = base.lens.inverse(
        view.re.sub(&base.re).to_f64() / base.span(),
        view.im.sub(&base.im).to_f64() / base.span(),
    );
    [x * f64::from(rect.height()), -y * f64::from(rect.height())]
}
fn screen(base: &View, view: &View, rect: Rect) -> Pos2 {
    let [x, y] = projected(base, view, rect);
    let limit = rect.size() * 0.5 - vec2(16., 16.).min(rect.size() * 0.25);
    let scale = (f64::from(limit.x) / x.abs())
        .min(f64::from(limit.y) / y.abs())
        .min(1.);
    rect.center() + vec2((x * scale) as f32, (y * scale) as f32)
}

// Clip in view space before converting to painter coordinates. Parameterise
// along the dominant axis so even a distant endpoint cannot overflow f32.
fn segment(base: &View, a: &View, b: &View, rect: Rect) -> Option<[Pos2; 2]> {
    // Rebase on the closest point to the camera using exact products.
    // Converting either endpoint first can erase the entire visible span.
    let origin = |start: &View, end: &View| {
        let x = start.re.sub(&base.re).0;
        let y = start.im.sub(&base.im).0;
        let dx = end.re.sub(&start.re).0;
        let dy = end.im.sub(&start.im).0;
        let denom = &dx * &dx + &dy * &dy;
        if denom == num_bigint::BigInt::default() {
            return None;
        }
        let dot = &x * &dx + &y * &dy;
        let mut v = base.clone();
        v.re.0 += x - dx * &dot / &denom;
        v.im.0 += y - dy * dot / denom;
        Some(projected(base, &v, rect))
    };
    let mut near = origin(a, b)?;
    let mut a = projected(base, a, rect);
    let mut b = projected(base, b, rect);
    let mut half = [f64::from(rect.width()) / 2., f64::from(rect.height()) / 2.];
    let vertical = (b[1] - a[1]).abs() > (b[0] - a[0]).abs();
    if vertical {
        a.swap(0, 1);
        b.swap(0, 1);
        half.swap(0, 1);
        near.swap(0, 1);
    }
    if a[0] > b[0] {
        std::mem::swap(&mut a, &mut b);
    }
    let mut lo = a[0].max(-half[0]);
    let mut hi = b[0].min(half[0]);
    if lo >= hi {
        return None;
    }
    let slope = (b[1] - a[1]) / (b[0] - a[0]);
    let intercept = near[1] - near[0] * slope;
    if slope == 0. {
        if intercept.abs() > half[1] {
            return None;
        }
    } else {
        let y0 = (-half[1] - intercept) / slope;
        let y1 = (half[1] - intercept) / slope;
        lo = lo.max(y0.min(y1));
        hi = hi.min(y0.max(y1));
    }
    (lo < hi).then(|| {
        [lo, hi].map(|x| {
            let y = slope.mul_add(x, intercept);
            rect.center()
                + if vertical {
                    vec2(y as f32, x as f32)
                } else {
                    vec2(x as f32, y as f32)
                }
        })
    })
}

fn drag_view(base: &View, v: &mut View, delta: Vec2, height: f32) -> bool {
    let [x, y] = base.lens.map(delta.x as f64, -delta.y as f64);
    let step = base.span() / height as f64;
    v.translate(x * step, y * step)
}

impl Studio {
    pub(super) fn path_controls(&mut self, ui: &mut egui::Ui) {
        if ui
            .checkbox(&mut self.path_overlay.open, "Edit camera path on canvas")
            .changed()
        {
            self.path_overlay.cancel();
            if self.path_overlay.open {
                self.timeline.pause();
                self.timeline.preview = false;
                self.stop_navigation();
                self.needs_render = true;
            }
        }
        if self.path_overlay.open && !self.timeline.preview {
            ui.small("Drag A (start) or B (end). Dots mark equal times. Rings mark offscreen centres. Esc restores the original path.");
        }
        if self.path_overlay.open || self.video_start.is_some() || self.video_end.is_some() {
            let q = self.video_request(None);
            let n = self
                .timeline
                .output_frame(q.timing())
                .min(q.options.output_frames().saturating_sub(2));
            if q.options.sample(n).transition() || q.options.sample(n + 1).transition() {
                ui.small("Blend transition · travel measures the moving layer.");
            }
            let now = q.centre_step(n);
            let (peak, i) = q.peak_step();
            if now >= 1e5 {
                ui.small(format!("Centre travel · {now:.2e} px/frame"));
            } else {
                ui.small(format!("Centre travel · {now:.1} px/frame"));
            }
            let display = |v: f64| {
                if v >= 1e5 {
                    format!("{v:.2e}")
                } else {
                    format!("{v:.1}")
                }
            };
            let text = format!(
                "Estimated peak {} px · frame {}",
                display(peak),
                (i + 2).min(q.options.output_frames())
            );
            if peak > q.options.height as f64 * 0.25 {
                ui.colored_label(ui.visuals().warn_fg_color,format!("Large jump · {text}")).on_hover_text("Enable Follow zoom towards target, increase duration or move the captures closer.");
            } else {
                ui.small(text);
            }
        }
    }

    pub(super) fn paint_path(&mut self, ui: &mut egui::Ui, rect: Rect) {
        if self.project_modal_open() {
            // Finish the gesture at the last visible position. Escape belongs to the modal.
            self.path_overlay.cancel();
        } else if navigation::cancelled(ui.ctx()) || rect.width().min(rect.height()) < 80. {
            if ui.input(|i| i.key_pressed(egui::Key::Escape))
                && let Some(drag) = self.path_overlay.drag.take()
            {
                [self.video_start, self.video_end] = drag.original;
            }
            self.path_overlay.cancel();
            return;
        }
        let q = self.video_request(None);
        let base = self.view.clone().with_camera(&self.colours.camera);
        let a = screen(&base, &q.start, rect);
        let b = screen(&base, &q.end, rect);
        let accent = self.appearance.theme.accent();
        let painter = ui.painter().with_clip_rect(rect);
        if let Some(d) = &self.path_overlay.drag {
            let ghost = Color32::from_white_alpha(130);
            if let Some(line) = segment(&base, &d.path[0], &d.path[1], rect) {
                painter.line_segment(line, egui::Stroke::new(1., ghost));
            }
            for v in &d.path {
                painter.circle_stroke(screen(&base, v, rect), 9., (1., ghost));
            }
        }
        if let Some(line) = segment(&base, &q.start, &q.end, rect) {
            painter.line_segment(line, egui::Stroke::new(4., Color32::BLACK));
            painter.line_segment(line, egui::Stroke::new(1.5, accent));
        }
        for i in 1..16 {
            let p = crate::timeline::Position::from_fraction(i as f64 / 16.);
            let v = q.geometry_at(p).0;
            let [x, y] = projected(&base, &v, rect);
            let point = rect.center() + vec2(x as f32, y as f32);
            if rect.contains(point) {
                painter.circle_filled(point, 2.5, accent);
            }
        }
        // Separate square hit targets on at least one axis, even diagonally.
        let span = (b - a).abs().max_elem();
        let offset = if span == 0. {
            vec2(17., 0.)
        } else {
            (b - a) / span * ((34. - span).max(0.) * 0.5)
        };
        let offset = self.path_overlay.drag.as_ref().map_or(offset, |d| d.offset);
        let bar = Rect::from_min_size(rect.left_top() + vec2(6., 6.), vec2(170., 23.));
        let done = Rect::from_min_size(rect.right_top() + vec2(-66., 6.), vec2(60., 25.));
        let mut placed: Option<Pos2> = None;
        for (end, anchor, label) in [(false, a, "A"), (true, b, "B")] {
            let p = if end {
                anchor + offset
            } else {
                anchor - offset
            };
            let bounds = rect.shrink(16.);
            let mut p = bounds.clamp(p);
            for control in [bar, done] {
                if rect.height() >= 100.
                    && rect.width() > if control == done { 245. } else { 185. }
                    && control.expand(16.).contains(p)
                {
                    p.y = control.bottom() + 21.;
                }
            }
            if let Some(first) = placed
                && (first - p).abs().max_elem() < 32.
            {
                p.x = if first.x + 33. <= bounds.right() {
                    first.x + 33.
                } else {
                    first.x - 33.
                };
                if rect.height() >= 100. && p.y < rect.top() + 48. {
                    p.y = rect.top() + 48.;
                }
            }
            placed = Some(p);
            let [x, y] = projected(&base, if end { &q.end } else { &q.start }, rect);
            if !rect.contains(rect.center() + vec2(x as f32, y as f32)) {
                painter.circle_stroke(p, 15., (1.5, accent));
            }
            if self.path_overlay.blocked == Some(end) {
                painter.circle_stroke(p, 17., (3., Color32::LIGHT_RED));
            }
            let response = ui
                .interact(
                    Rect::from_center_size(p, vec2(31., 31.)),
                    ui.scope_id().with(("path-end", end)),
                    Sense::drag(),
                )
                .on_hover_cursor(egui::CursorIcon::Grab);
            painter.line_segment([anchor, p], egui::Stroke::new(1., accent));
            painter.circle_filled(p, 13., if end { Color32::WHITE } else { accent });
            painter.text(
                p,
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(15.),
                Color32::BLACK,
            );
            if !self.project_modal_open()
                && let Some(delta) = navigation::drag_step(
                    &response,
                    &mut self.path_overlay.pointer[usize::from(end)],
                )
            {
                if delta == Vec2::ZERO {
                    continue;
                }
                let drag = self.path_overlay.drag.get_or_insert_with(|| PathDrag {
                    height: rect.height(),
                    base: base.clone(),
                    original: [self.video_start.clone(), self.video_end.clone()],
                    path: [q.start.clone(), q.end.clone()],
                    offset,
                    displacement: Vec2::ZERO,
                });
                drag.displacement += delta;
                let mut path = drag.path.clone();
                let conflict = self.coordinate_dirty && drag.original.iter().any(Option::is_none);
                if conflict
                    || !drag_view(
                        &drag.base,
                        &mut path[usize::from(end)],
                        drag.displacement,
                        drag.height,
                    )
                {
                    self.path_overlay.blocked = Some(end);
                    [self.video_start, self.video_end] = drag.original.clone();
                    self.project_files.status = if conflict {
                        "Apply or discard precise coordinates before capturing."
                    } else {
                        "Path blocked at coordinate limit. No captures changed."
                    }
                    .into();
                } else {
                    if self.path_overlay.blocked.take().is_some()
                        && matches!(
                            self.project_files.status.as_str(),
                            "Path blocked at coordinate limit. No captures changed."
                                | "Apply or discard precise coordinates before capturing."
                        )
                    {
                        self.project_files.status.clear();
                    }
                    [self.video_start, self.video_end] = if drag.displacement == Vec2::ZERO {
                        drag.original.clone()
                    } else {
                        path.map(Some)
                    };
                }
                ui.ctx().request_repaint();
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.path_overlay.cancel();
        }

        if rect.width() > 245.
            && rect.height() >= 100.
            && ui.put(done, egui::Button::new("Done")).clicked()
        {
            self.path_overlay.open = false;
            self.path_overlay.cancel();
        }
        if rect.height() < 100. || rect.width() < 185. {
            return;
        }
        painter.rect_filled(bar, 4., Color32::from_black_alpha(205));
        painter.text(
            pos2(bar.left() + 6., bar.center().y),
            egui::Align2::LEFT_CENTER,
            "A   Start     •     B   End",
            egui::FontId::proportional(13.),
            Color32::WHITE,
        );
    }
}

#[test]
fn handles_separate_and_drag_on_a_deep_rotated_view() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    studio.view.zoom = 150.;
    studio.colours.camera.axes[0] = 45.;
    studio.path_overlay.open = true;
    studio.quality = 0.25;
    let before = studio.view.clone();
    let draw = |s: &mut Studio, events| {
        headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500., 320.))),
                events,
                ..Default::default()
            },
            |ui| s.canvas(ui),
        )
    };
    let frame = draw(&mut studio, vec![]);
    let at = frame
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.job.text == "B" => {
                Some(t.galley.rect.translate(t.pos.to_vec2()).center())
            }
            _ => None,
        })
        .unwrap();
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: Default::default(),
    };
    draw(
        &mut studio,
        vec![egui::Event::PointerMoved(at), button(at, true)],
    );
    let to = at + vec2(70., 0.);
    draw(&mut studio, vec![egui::Event::PointerMoved(to)]);
    draw(&mut studio, vec![button(to, false)]);
    assert_eq!(studio.video_start.as_ref().unwrap().re, before.re);
    assert_ne!(studio.video_end.as_ref().unwrap().re, before.re);
    assert_ne!(studio.video_end.as_ref().unwrap().im, before.im);
    assert_eq!(studio.view.re, before.re);
}

#[cfg(test)]
mod test_overlay;

#[cfg(test)]
include!("path_overlay/audit_path.rs");
