use super::*;
use egui::{Event, Pos2, pos2, vec2};
fn click(p: Pos2, down: bool) -> Event {
    Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed: down,
        modifiers: Default::default(),
    }
}
fn drive(ctx: &egui::Context, s: &mut Studio, events: Vec<Event>) -> egui::FullOutput {
    headless(
        ctx,
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(940., 850.))),
            events,
            ..Default::default()
        },
        |ui| {
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(280., 800.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(280.);
                        s.explore(ui);
                    },
                );
                let (r, response) =
                    ui.allocate_exact_size(vec2(600., 500.), egui::Sense::click_and_drag());
                s.navigate_canvas(&response, r);
            });
        },
    )
}
fn choose(ctx: &egui::Context, s: &mut Studio, name: &str) {
    let frame = drive(ctx, s, vec![]);
    let p = frame
        .shapes
        .iter()
        .find_map(|it| match &it.shape {
            egui::Shape::Text(t) if t.galley.job.text == name => {
                Some(t.galley.rect.translate(t.pos.to_vec2()).center())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Button {name} missing"));
    drive(ctx, s, vec![Event::PointerMoved(p), click(p, true)]);
    drive(ctx, s, vec![click(p, false)]);
}
#[test]
fn explore_controls_drive_real_canvas_under_rotated_lens() {
    for (name, link) in [
        ("Neither", [false, false]),
        ("A", [true, false]),
        ("B", [false, true]),
        ("Both", [true, true]),
    ] {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        s.view.zoom = 190.;
        s.colours.camera.axes[..3].copy_from_slice(&[57., -60., 2.75]);
        choose(&ctx, &mut s, "A · live");
        choose(&ctx, &mut s, "B · from A");
        choose(&ctx, &mut s, "Move camera path with preview");
        assert!(s.follow_path, "checkbox failed {name}");
        choose(&ctx, &mut s, name);
        assert_eq!(s.follow_path, link != [false; 2]);
        assert_eq!(s.linked_points, link);
        let old = s.view.clone();
        let a = pos2(490., 212.);
        let b = a + vec2(44., 20.);
        let c = b + vec2(16., 10.);
        drive(&ctx, &mut s, vec![Event::PointerMoved(a)]);
        drive(&ctx, &mut s, vec![click(a, true)]);
        drive(&ctx, &mut s, vec![Event::PointerMoved(b)]);
        drive(&ctx, &mut s, vec![Event::PointerMoved(c), click(c, false)]);
        let [x, y] = s.pan_offsets();
        eprintln!("selected {name}, x {x}, y {y}");
        assert!((x + 0.12).abs() < 1e-11 && (y - 0.06).abs() < 1e-11);
        let q = s.video_request(None);
        for (k, v) in [q.start, q.end].iter().enumerate() {
            let expected = if link[k] { &s.view } else { &old };
            assert_eq!(v.re, expected.re);
            assert_eq!(v.im, expected.im);
        }
        choose(&ctx, &mut s, "Centre pan");
        for v in [
            &s.view,
            s.video_start.as_ref().unwrap(),
            s.video_end.as_ref().unwrap(),
        ] {
            assert_eq!(v.re, old.re);
            assert_eq!(v.im, old.im);
        }
    }
}
#[test]
fn repeated_linked_roundtrips() {
    let mut s = Studio::with_context(&egui::Context::default());
    let mut n = 0;
    for z in [0., 8., 130., 200.] {
        for rot in [-180., -45., 0., 91., 179.] {
            for tilt in [-65., 0., 65.] {
                for lens in [0.5, 1., 3.] {
                    for links in [[true, false], [false, true], [true, true]] {
                        s.view.zoom = z;
                        s.reset_pan_sliders();
                        s.colours.camera.axes[..3].copy_from_slice(&[rot, tilt, lens]);
                        let mut b = s.view.clone();
                        b.translate(b.span() * 0.3, -b.span() * 0.2);
                        s.video_start = Some(s.view.clone());
                        s.video_end = Some(b);
                        s.follow_path = true;
                        s.linked_points = links;
                        let q0 = s.video_request(None);
                        for _ in 0..4 {
                            assert!(s.pan_by(-0.11, 0.02));
                        }
                        let q1 = s.video_request(None);
                        assert_eq!(
                            q0.start.re != q1.start.re || q0.start.im != q1.start.im,
                            links[0]
                        );
                        assert_eq!(q0.end.re != q1.end.re || q0.end.im != q1.end.im, links[1]);
                        s.set_pan_offsets(0., 0.);
                        let q = s.video_request(None);
                        assert_eq!(
                            (q0.start.re, q0.start.im, q0.end.re, q0.end.im),
                            (q.start.re, q.start.im, q.end.re, q.end.im)
                        );
                        n += 1;
                    }
                }
            }
        }
    }
    eprintln!("Linked pans and exact returns {n}");
    assert_eq!(n, 540);
}

#[test]
fn full_zoom_control_release() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.quality = 0.25;
    s.appearance.left = true;
    let draw = |s: &mut Studio, events| {
        headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1450., 1120.))),
                events,
                ..Default::default()
            },
            |ui| s.draw(ui),
        )
    };
    draw(&mut s, vec![]);
    let frame = draw(&mut s, vec![]);
    let label = frame
        .shapes
        .iter()
        .find_map(|it| match &it.shape {
            egui::Shape::Text(t) if t.galley.job.text == "Zoom" => Some(t.pos),
            _ => None,
        })
        .unwrap();
    let rail = frame
        .shapes
        .iter()
        .find_map(|it| match &it.shape {
            egui::Shape::Rect(r)
                if r.rect.width() > 180.
                    && r.rect.height() < 15.
                    && r.rect.left() < 70.
                    && r.rect.top() > label.y =>
            {
                Some(r.rect)
            }
            _ => None,
        })
        .unwrap();
    let p = pos2(rail.right() - 2., rail.center().y);
    draw(&mut s, vec![Event::PointerMoved(p)]);
    draw(&mut s, vec![click(p, true)]);
    draw(&mut s, vec![]);
    let before = s.view.zoom;
    eprintln!("zoom {label:?} slider {rail:?} pressed {before}");
    assert!(before > 15.);
    draw(&mut s, vec![click(p, false)]);
    assert_eq!(before, s.view.zoom, "stationary release changed zoom");
}

#[test]
fn holding_zoom_rail_then_releasing_at_interior_position() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.quality = 0.25;
    s.appearance.left = true;
    let draw = |s: &mut Studio, events| {
        headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1450., 1120.))),
                events,
                ..Default::default()
            },
            |ui| s.draw(ui),
        )
    };
    draw(&mut s, vec![]);
    draw(&mut s, vec![]);
    let a = pos2(65., 349.);
    let b = pos2(216., 349.);
    draw(&mut s, vec![Event::PointerMoved(a)]);
    draw(&mut s, vec![click(a, true)]);
    draw(&mut s, vec![Event::PointerMoved(b)]);
    let before = s.view.zoom;
    assert!(before > 12. && before < 18., "incorrect hit {before}");
    draw(&mut s, vec![click(b, false)]);
    let after = s.view.zoom;
    eprintln!("interior rail zoom {before} -> {after}");
    assert_eq!(before, after);
}
