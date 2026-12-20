use super::*;
use crate::app::{Studio, headless};

fn panel(
    ctx: &egui::Context,
    s: &mut Studio,
    fx: bool,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    headless(
        ctx,
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(pos2(0., 0.), vec2(430., 2300.))),
            events,
            ..Default::default()
        },
        |ui| {
            if fx {
                s.effects_controls(ui);
            } else {
                s.camera_controls(ui);
            }
        },
    )
}
fn control(f: &egui::FullOutput, prefix: &str) -> egui::Pos2 {
    f.shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.job.text.starts_with(prefix) => {
                Some(t.galley.rect.translate(t.pos.to_vec2()).center())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing {prefix}"))
}
fn pointer(p: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: p,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: Default::default(),
    }
}
fn click(ctx: &egui::Context, s: &mut Studio, fx: bool, prefix: &str) {
    let p = control(&panel(ctx, s, fx, vec![]), prefix);
    panel(
        ctx,
        s,
        fx,
        vec![
            egui::Event::PointerMoved(p),
            pointer(p, true),
            pointer(p, false),
        ],
    );
}
fn adjacent_deletion(fx: bool) {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    ctx.all_styles_mut(|st| st.animation_time = 0.);
    s.video_options.seconds = 1.;
    s.video_options.fps = 4;
    s.video_options.ping_pong = false;
    s.video_options.repeat_count = 1;
    let t = s.video_timing();
    let a = t.position(0);
    let b = t.position(1);
    s.colours.camera.recorded = true;
    s.colours.camera.keys = vec![(a, [15., 0., 1.]), (b, [35., 0., 1.])];
    s.colours.effects.recorded = true;
    s.colours.effects.enabled = true;
    s.colours.effects.keys = vec![(a, [0.1; 16]), (b, [0.6; 16])];
    s.timeline.play_from_start(&s.video_options);
    click(
        &ctx,
        &mut s,
        fx,
        if fx { "Effects" } else { "Camera · advanced" },
    );
    let p = control(&panel(&ctx, &mut s, fx, vec![]), "Remove key");
    panel(
        &ctx,
        &mut s,
        fx,
        vec![egui::Event::PointerMoved(p), pointer(p, true)],
    );
    if s.timeline.playback.is_some() {
        s.timeline.playback = Some((Instant::now() - Duration::from_millis(300), 0));
        s.timeline.advance(&ctx, t);
        assert_eq!(s.timeline.position, b);
    }
    panel(&ctx, &mut s, fx, vec![pointer(p, false)]);
    let remains: Vec<_> = if fx {
        s.colours.effects.keys.iter().map(|k| k.0).collect()
    } else {
        s.colours.camera.keys.iter().map(|k| k.0).collect()
    };
    assert_eq!(remains.len(), 1, "the pressed key should have been deleted");
    assert!(
        remains.contains(&b),
        "pressed Remove key on first key yet second key was deleted, remaining: {remains:?}"
    );
}
#[test]
fn camera_remove_never_deletes_next_frame_key() {
    adjacent_deletion(false);
}
#[test]
fn effects_remove_never_deletes_next_frame_key() {
    adjacent_deletion(true);
}
#[test]
fn collision_picker_selects_correct_fx_key_on_reverse_pass() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    ctx.all_styles_mut(|st| st.animation_time = 0.);
    s.video_options.seconds = 1.;
    s.video_options.fps = 4;
    s.video_options.ping_pong = true;
    s.video_options.repeat_count = 3;
    let t = s.video_timing();
    let old = Timing {
        fps: 30,
        seconds: 1.,
    };
    let a = (old.position(8), [0.1; 16]);
    let b = (old.position(9), [0.7; 16]);
    s.colours.effects.recorded = true;
    s.colours.effects.enabled = true;
    s.colours.effects.keys = vec![a, b];
    s.timeline.set_repeats(&s.video_options);
    s.timeline.retime(t);
    s.timeline.display_output(t, 11);
    click(&ctx, &mut s, true, "Effects");
    click(&ctx, &mut s, true, "Key 2 ·");
    assert_eq!(s.timeline.position, b.0);
    assert_eq!(s.timeline.output_frame(t), 11);
    click(&ctx, &mut s, true, "Remove key");
    assert_eq!(s.colours.effects.keys, vec![a]);
}
#[test]
fn interpolated_camera_key_keeps_project_valid() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    ctx.all_styles_mut(|st| st.animation_time = 0.);
    s.video_options.seconds = 100.;
    s.video_options.fps = 120;
    let t = s.video_timing();
    s.colours.camera.recorded = true;
    s.colours.camera.keys = vec![
        (Position::START, [0., -64.997, 1.]),
        (Position::END, [0., 65., 1.]),
    ];
    assert!(s.colours.camera.valid());
    let d = tempfile::tempdir().unwrap();
    s.project_snapshot()
        .write(&d.path().join("before.mandelbrot"))
        .unwrap();
    s.timeline.seek_cinema(t.position(t.last_frame() - 1), t);
    click(&ctx, &mut s, false, "Camera · advanced");
    click(&ctx, &mut s, false, "Insert current pose");
    assert_eq!(s.colours.camera.keys.len(), 3);
    let result = s
        .project_snapshot()
        .write(&d.path().join("after.mandelbrot"));
    eprintln!("Write after insert: {result:?}");
    assert!(
        s.colours.camera.valid(),
        "invalid inserted key {:?}",
        s.colours.camera.keys[1]
    );
}
