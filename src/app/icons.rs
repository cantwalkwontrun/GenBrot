use eframe::egui::{self, Rect, Response, Stroke, StrokeKind, Ui, vec2};

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Sidebar { left: bool, expanded: bool },
    Pin(bool),
    Die,
    Lock(bool),
    Save,
}

impl Icon {
    fn label(self) -> &'static str {
        match self {
            Self::Sidebar {
                left: true,
                expanded: true,
            } => "Hide controls",
            Self::Sidebar {
                left: true,
                expanded: false,
            } => "Show controls",
            Self::Sidebar {
                left: false,
                expanded: true,
            } => "Hide colour and detail",
            Self::Sidebar {
                left: false,
                expanded: false,
            } => "Show colour and detail",
            Self::Die => "Randomise this setting, even when locked",
            Self::Lock(true) => "Unlock for group randomisation",
            Self::Lock(false) => "Keep this setting during group randomisation",
            Self::Pin(true) => "Unpin variation",
            Self::Pin(false) => "Pin variation",
            Self::Save => "Save to My saved presets",
        }
    }

    pub fn button(self, ui: &Ui, rect: Rect, id: egui::Id) -> Response {
        let response = ui
            .interact(rect, id, egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), self.label())
        });
        let active = matches!(self, Self::Pin(true) | Self::Lock(true));
        let visuals = ui.visuals();
        let accent = visuals.hyperlink_color;
        let colour = if active { visuals.panel_fill } else { accent };
        let painter = ui.painter();
        let highlighted = response.hovered() || response.has_focus();
        if matches!(self, Self::Sidebar { .. }) {
            if highlighted {
                painter.rect_filled(rect, 6, visuals.widgets.hovered.bg_fill);
            }
        } else {
            let fill = if active {
                accent
            } else if highlighted {
                visuals.widgets.hovered.bg_fill
            } else {
                visuals.window_fill
            };
            painter.rect_filled(rect, 5, fill);
            let edge = if highlighted {
                accent
            } else {
                accent.gamma_multiply(0.36)
            };
            painter.rect_stroke(rect, 5, Stroke::new(1., edge), StrokeKind::Inside);
        }
        let centre = rect.center();
        let point = |x: f32, y: f32| centre + vec2(x, y);
        let line = Stroke::new(1.6, colour);
        let path = |points: &[(f32, f32)]| {
            painter.add(egui::Shape::line(
                points.iter().map(|&(x, y)| point(x, y)).collect(),
                line,
            ));
        };
        match self {
            Self::Sidebar { left, expanded } => {
                let dx = if left == expanded { -2.75 } else { 2.75 };
                for x in [-3.5, 3.5] {
                    path(&[(x - dx, -5.5), (x + dx, 0.), (x - dx, 5.5)]);
                }
            }
            Self::Die => {
                painter.rect_stroke(
                    Rect::from_center_size(centre, vec2(14., 14.)),
                    3,
                    line,
                    StrokeKind::Inside,
                );
                for (x, y) in [(-3., -3.), (3., -3.), (0., 0.), (-3., 3.), (3., 3.)] {
                    painter.circle_filled(point(x, y), 1.15, colour);
                }
            }
            Self::Lock(locked) => {
                painter.rect_filled(
                    Rect::from_center_size(point(0., 3.), vec2(12., 9.)),
                    2,
                    colour,
                );
                path(&[
                    (-3.5, 0.),
                    (-3.5, -4.),
                    (-2., -6.),
                    (2., -6.),
                    (3.5, -4.),
                    (3.5, if locked { 0. } else { -3. }),
                ]);
                painter.circle_filled(
                    point(0., 3.),
                    1.4,
                    if active { accent } else { visuals.window_fill },
                );
            }
            Self::Pin(pinned) => {
                let head = [
                    (-4., -7.),
                    (4., -7.),
                    (3., -5.),
                    (3., -2.),
                    (6., 1.),
                    (6., 2.),
                    (-6., 2.),
                    (-6., 1.),
                    (-3., -2.),
                    (-3., -5.),
                    (-4., -7.),
                ];
                if pinned {
                    painter.add(egui::Shape::convex_polygon(
                        vec![
                            point(-3., -6.),
                            point(3., -6.),
                            point(3., 1.),
                            point(-3., 1.),
                        ],
                        colour,
                        Stroke::NONE,
                    ));
                }
                path(&head);
                path(&[(0., 2.), (0., 7.)]);
            }
            Self::Save => {
                path(&[
                    (-7., -7.),
                    (3., -7.),
                    (7., -3.),
                    (7., 7.),
                    (-7., 7.),
                    (-7., -7.),
                ]);
                path(&[(-4., -7.), (-4., -2.), (2., -2.), (2., -7.)]);
                path(&[(-4., 7.), (-4., 2.), (4., 2.), (4., 7.)]);
            }
        }
        response.on_hover_text(self.label())
    }
}
