use super::*;
use crate::app::headless;
#[test]
fn retiming_applied_zoom_keeps_at_least_one_visible_zoomed_frame() {
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|style| style.animation_time = 0.);
    let mut s = Studio::with_context(&ctx);
    s.video_options.fps = 8;
    s.video_options.seconds = 5.;
    s.video_options.colour_speed = 0.;
    s.video_options.ping_pong = false;
    s.video_options.blend_frames = 1;
    let draw = |s: &mut Studio, events| {
        headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(260., 720.),
                )),
                events,
                ..Default::default()
            },
            |ui| s.motion_controls(ui),
        )
    };
    let find = |frame: &egui::FullOutput, label: &str| {
        frame
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t)
                    if t.galley.job.text == label
                        || (label == "Forward duration"
                            && t.galley.job.text.starts_with(label)) =>
                {
                    Some(t.galley.rect.translate(t.pos.to_vec2()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {label}"))
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: Default::default(),
    };
    let f = draw(&mut s, vec![]);
    let at = find(&f, "Animate camera").center();
    draw(
        &mut s,
        vec![
            egui::Event::PointerMoved(at),
            button(at, true),
            button(at, false),
        ],
    );
    for label in ["Zoom in", "Apply and play", "Back to live"] {
        let p = find(&draw(&mut s, vec![]), label).center();
        draw(
            &mut s,
            vec![
                egui::Event::PointerMoved(p),
                button(p, true),
                button(p, false),
            ],
        );
    }
    let q = s.video_request(None);
    assert!(
        q.end.zoom > q.start.zoom && q.options.active_blend() == 1 && q.timing().frames() == 40
    );
    let r = find(&draw(&mut s, vec![]), "Forward duration");
    let at = egui::pos2(r.left() + 8., r.bottom() + 12.);
    draw(
        &mut s,
        vec![egui::Event::PointerMoved(at), button(at, true)],
    );
    draw(&mut s, vec![button(at, false)]);
    let q = s.video_request(None);
    let timing = q.timing();
    eprintln!(
        "Applied zoom from {} to {} retimed to {} frames, active blend {}",
        q.start.zoom,
        q.end.zoom,
        timing.frames(),
        q.options.active_blend()
    );
    assert!(timing.frames() < 40);
    assert!(
        (1..timing.frames()).any(|i| q.options.blend_weight(i) < 1.
            && q.geometry_at(timing.position(i)).0.zoom > q.start.zoom),
        "All output frames are the start image after shortening the applied zoom"
    );
}
#[test]
fn group_rolls_preserve_every_locked_slider() {
    for seed in 1..=512u64 {
        let mut r = Roll(seed);
        let locks = (r.unit().to_bits() as u64) << 16 | (r.unit().to_bits() as u64 & 65535);
        let mut fx = Effects::default();
        fx.weights.fill(0.63);
        fx.levels.fill(0.18);
        fx.held[6] = Some(0.28);
        fx.manual = 0x182;
        let mut cam = Camera {
            animate: true,
            ..Default::default()
        };
        let before_cam = cam.clone();
        let before = fx.clone();
        r.effects(&mut fx, locks);
        r.camera(&mut cam, locks);
        assert!(fx.valid() && cam.valid());
        let locked = |i: usize| locks & (1 << i) != 0;
        for i in 0..8 {
            if locked(i) {
                assert_eq!(cam.axes[i], before_cam.axes[i]);
            }
        }
        for i in 0..15 {
            if locked(LEVEL + i) {
                assert_eq!(fx.base()[i], before.base()[i]);
            }
        }
        for i in 0..12 {
            if locked(WEIGHT + i) {
                assert_eq!(fx.weights[i], before.weights[i]);
            }
        }
        if locked(MIX) {
            assert_eq!(fx.mix, before.mix);
        }
        if locked(HOLD) {
            assert_eq!(fx.hold, before.hold);
        }
    }
}
