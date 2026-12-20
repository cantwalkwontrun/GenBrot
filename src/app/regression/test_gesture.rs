use super::*;
use egui::{Event, Pos2, pos2, vec2};

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}

fn input(events: Vec<Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(500., 400.))),
        focused: !events.contains(&Event::WindowFocused(false)),
        events,
        ..Default::default()
    }
}

#[test]
fn canvas_first_large_motion_and_up_together() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    let mut draw = |events| {
        headless(&ctx, input(events), |ui| {
            let (rect, response) =
                ui.allocate_exact_size(vec2(400., 300.), egui::Sense::click_and_drag());
            s.navigate_canvas(&response, rect);
        });
        s.pan_offsets()
    };
    let a = pos2(100., 100.);
    let b = pos2(160., 115.);
    draw(vec![Event::PointerMoved(a)]);
    draw(vec![button(a, true)]);
    let last = draw(vec![Event::PointerMoved(b), button(b, false)]);
    assert!(
        (last[0] + 0.2).abs() < 1e-10 && (last[1] - 0.05).abs() < 1e-10,
        "fast pan lost {last:?}"
    );
}

fn rail(ctx: &egui::Context, s: &mut Studio, events: Vec<Event>) -> Pos2 {
    let mut centre = Pos2::ZERO;
    headless(ctx, input(events), |ui| {
        ui.spacing_mut().slider_width = 280.;
        let left = ui.cursor().left();
        s.pan_control(ui, true);
        centre = pos2(left + 140., ui.min_rect().bottom() - 8.);
    });
    centre
}

#[test]
fn rail_release_then_hover_does_not_move_view() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    let a = rail(&ctx, &mut s, vec![]);
    let b = a + vec2(42., 0.);
    let c = a + vec2(106., 0.);
    rail(&ctx, &mut s, vec![Event::PointerMoved(a), button(a, true)]);
    rail(&ctx, &mut s, vec![Event::PointerMoved(b)]);
    let before = s.pan_offsets();
    assert!(before[0] > 0.1);
    rail(&ctx, &mut s, vec![button(b, false), Event::PointerMoved(c)]);
    assert_eq!(
        s.pan_offsets(),
        before,
        "post-release hover leaked into rail"
    );
}

#[test]
fn rail_after_refocus_requires_a_new_press() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    let a = rail(&ctx, &mut s, vec![]);
    rail(&ctx, &mut s, vec![Event::PointerMoved(a), button(a, true)]);
    rail(&ctx, &mut s, vec![Event::PointerMoved(a + vec2(42., 0.))]);
    let before = s.pan_offsets();
    assert!(before[0] > 0.1);
    rail(&ctx, &mut s, vec![Event::WindowFocused(false)]);
    assert!(s.pan_drag.is_none());
    rail(
        &ctx,
        &mut s,
        vec![
            Event::WindowFocused(true),
            Event::PointerMoved(a + vec2(103., 0.)),
        ],
    );
    assert_eq!(
        s.pan_offsets(),
        before,
        "cancelled rail resumed without a new press"
    );
}

#[test]
fn coordinate_handle_uses_only_motion_since_press() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    let draw = |s: &mut Studio, events| {
        let mut centre = Pos2::ZERO;
        headless(&ctx, input(events), |ui| {
            centre = s.coordinate_row(ui, true).rect.center()
        });
        centre
    };
    let a = draw(&mut s, vec![Event::PointerMoved(pos2(200., 120.))]);
    let original = s.view.re.clone();
    draw(&mut s, vec![Event::PointerMoved(a), button(a, true)]);
    assert_eq!(
        s.view.re, original,
        "pre-press movement changed coordinate on mouse down"
    );
}

#[test]
fn coordinate_handle_final_motion_matches_separate_motion_event() {
    let run = |combine: bool| {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        let mut draw = |events| {
            let mut centre = Pos2::ZERO;
            headless(&ctx, input(events), |ui| {
                centre = s.coordinate_row(ui, true).rect.center()
            });
            centre
        };
        let a = draw(vec![]);
        let b = a + vec2(22., 0.);
        let c = a + vec2(57., 0.);
        draw(vec![Event::PointerMoved(a)]);
        draw(vec![button(a, true)]);
        draw(vec![Event::PointerMoved(b)]);
        if combine {
            draw(vec![Event::PointerMoved(c), button(c, false)]);
        } else {
            draw(vec![Event::PointerMoved(c)]);
            draw(vec![button(c, false)]);
        }
        s.pan_offsets()
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn coordinate_handle_cancels_on_blur() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    let draw = |s: &mut Studio, events| {
        let mut centre = Pos2::ZERO;
        headless(&ctx, input(events), |ui| {
            centre = s.coordinate_row(ui, true).rect.center()
        });
        centre
    };
    let a = draw(&mut s, vec![]);
    draw(&mut s, vec![Event::PointerMoved(a), button(a, true)]);
    draw(&mut s, vec![Event::PointerMoved(a + vec2(25., 0.))]);
    let before = s.pan_offsets();
    assert_ne!(before, [0.; 2]);
    draw(
        &mut s,
        vec![
            Event::WindowFocused(false),
            Event::PointerMoved(a + vec2(80., 0.)),
        ],
    );
    assert_eq!(s.pan_offsets(), before);
}
