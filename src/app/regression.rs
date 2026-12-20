use super::dialogue::Decision;
use super::*;
use crate::timeline::{Interpolation, Position};

#[test]
fn reopen_reads_the_file_after_saving() {
    let mut studio = Studio::with_context(&egui::Context::default());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.mandelbrot");
    studio.iterations = 500;
    studio
        .project_files
        .save(path.clone(), &studio.project_snapshot())
        .unwrap();
    studio.iterations = 700;
    studio.open_project(path.clone(), false);
    assert!(studio.prompt.is_some());
    studio.resolve_prompt(&egui::Context::default(), Decision::Save);
    assert_eq!(studio.iterations, 700);
    assert!(!studio.project_files.is_dirty(&studio.project_snapshot()));
    assert!(studio.save_project(false));
    assert_eq!(Project::read(&path).unwrap().scene.iterations, 700);
}

#[test]
fn stale_window_cannot_overwrite_a_newer_project() {
    let ctx = egui::Context::default();
    let mut a = Studio::with_context(&ctx);
    let mut b = Studio::with_context(&ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shared.mandelbrot");
    a.project_files
        .save(path.clone(), &a.project_snapshot())
        .unwrap();
    b.open_project(path.clone(), false);
    a.iterations = 700;
    assert!(a.save_project(false));
    b.iterations = 800;
    assert!(!b.save_project(false));
    assert!(b.project_files.status.contains("Save As"));
    assert!(b.project_files.is_dirty(&b.project_snapshot()));
    assert_eq!(Project::read(&path).unwrap().scene.iterations, 700);
    let copy = dir.path().join("copy.mandelbrot");
    b.project_files
        .save(copy.clone(), &b.project_snapshot())
        .unwrap();
    assert_eq!(Project::read(&copy).unwrap().scene.iterations, 800);
}

#[test]
fn checkpoint_files_are_protected_from_save_as() {
    let mut studio = Studio::with_context(&egui::Context::default());
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("clip.mp4.frames");
    std::fs::create_dir(&folder).unwrap();
    let path = folder.join("resume.mandelbrot");
    let snapshot = studio.project_snapshot();
    snapshot.write(&path).unwrap();
    let before = std::fs::read(&path).unwrap();
    std::fs::write(folder.join("settings.json"), b"{}").unwrap();
    studio.open_project(path.clone(), false);
    assert!(studio.project_files.path.is_none());
    studio.iterations = 130;
    for name in [
        "resume.mandelbrot",
        "RESUME.MANDELBROT",
        "settings.json",
        "render.lock",
    ] {
        assert!(
            studio
                .project_files
                .save(folder.join(name), &studio.project_snapshot())
                .is_err()
        );
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(
        studio
            .project_files
            .save(
                dir.path().join("copy.mandelbrot"),
                &studio.project_snapshot()
            )
            .is_ok()
    );
}

#[test]
fn loading_presets_respects_cancel_and_saves_animation_before_replacing_it() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keys.mandelbrot");
    let recovery = dir.path().join("backup.mandelbrot");
    studio
        .project_files
        .save(path.clone(), &studio.project_snapshot())
        .unwrap();
    studio.project_files.recovery = Some(recovery.clone());
    studio.user_presets = vec![studio.project_snapshot().scene];
    studio.formula.load(Some(JULIA.settings()));
    studio
        .timeline
        .tracks
        .set_key("a", Position::START, 0.1)
        .unwrap();
    studio
        .project_files
        .observe(studio.project_snapshot(), false, &ctx);
    studio.project_files.flush();
    let keys = studio.timeline.tracks.clone();
    studio.load_user_preset(0);
    studio.resolve_prompt(&ctx, Decision::Cancel);
    assert_eq!(studio.timeline.tracks, keys);
    studio.load_user_preset(0);
    studio.resolve_prompt(&ctx, Decision::Save);
    assert!(studio.timeline.tracks.is_empty());
    assert_eq!(Project::read(&path).unwrap().tracks, keys);
    assert_eq!(Project::read(&recovery).unwrap().tracks, keys);
}

#[test]
fn navigation_and_invalid_autosaves_preserve_a_readable_recovery() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recovery.mandelbrot");
    studio.project_files.recovery = Some(path.clone());
    studio.view.re = Fixed::parse("999999").unwrap();
    studio.view.im = Fixed::parse("-999999").unwrap();
    studio.pan_by(1.0, -1.0);
    studio.view.zoom_at(2., 1., -1.);
    studio
        .project_files
        .observe(studio.project_snapshot(), false, &ctx);
    studio.project_files.flush();
    let valid = std::fs::read(&path).unwrap();
    Project::read(&path).unwrap();
    studio.view.re = Fixed::parse("1000001").unwrap();
    studio
        .project_files
        .observe(studio.project_snapshot(), false, &ctx);
    studio.project_files.flush();
    assert!(studio.project_files.autosave_error.is_some());
    assert_eq!(std::fs::read(&path).unwrap(), valid);
    studio.view.re = Fixed::zero();
    studio
        .project_files
        .observe(studio.project_snapshot(), false, &ctx);
    studio.project_files.flush();
    assert!(studio.project_files.autosave_error.is_none());
    assert_eq!(
        Project::read(&path).unwrap().scene.view().unwrap().re,
        Fixed::zero()
    );
}

#[test]
fn off_grid_hold_key_uses_export_frame_for_preview_without_moving_the_key() {
    let mut studio = Studio::with_context(&egui::Context::default());
    let old = Timing {
        seconds: 1.0,
        fps: 4,
    };
    studio.video_options.seconds = 1.0;
    studio.video_options.fps = 5;
    studio.formula.load(Some(JULIA.settings()));
    studio.timeline.preview = true;
    studio
        .timeline
        .tracks
        .set_key("a", Position::START, 0.0)
        .unwrap();
    studio
        .timeline
        .tracks
        .set_key("a", old.position(1), 1.0)
        .unwrap();
    studio
        .timeline
        .tracks
        .set_interpolation("a", Interpolation::Hold);
    let video = studio.video_request(studio.formula.active().unwrap());
    let timing = video.timing();
    studio.timeline.retime(timing);
    studio.timeline.position = old.position(1);
    let selected = studio.timeline.preview_position(timing);
    assert_eq!(selected, timing.position(1));
    let parameter = |pos| video.geometry_at(pos).1.unwrap().parameter(0).unwrap();
    assert_eq!(parameter(selected), 0.);
    assert_eq!(parameter(timing.position(2)), 1.);
    assert_eq!(parameter(studio.timeline.position), 1.);
    studio.schedule(40, 30);
    assert_eq!(
        studio.requested_timeline_time,
        Some(timing.seconds_at(selected))
    );
    let (rendered, _) = studio
        .receiver
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    let (view, formula) = video.geometry_at(timing.position(1));
    let request = RenderRequest {
        camera_aspect: Some(video.options.width as f64 / video.options.height as f64),
        generation: rendered.generation,
        view,
        formula,
        width: 40,
        height: 30,
        max_iterations: if rendered.preview {
            128
        } else {
            studio.iterations
        },
        samples: 1,
    };
    assert_eq!(
        rendered.values,
        fractal::render(&request, &studio.generation, rendered.preview)
            .unwrap()
            .values
    );
}

fn wait_for_image(studio: &mut Studio, ctx: &egui::Context) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        studio.receive();
        studio.update_texture(ctx);
        if !studio.rendering
            && !studio.colour_worker.busy
            && !studio.needs_colour
            && studio.displayed.is_some()
        {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn finish_png(studio: &mut Studio, ctx: &egui::Context) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while studio.png_worker.is_some() {
        studio.receive_png(ctx);
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn png_is_unavailable_for_drafts_and_until_the_final_texture_arrives() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    studio.timeline.preview = true;
    studio.schedule(32, 24);
    wait_for_image(&mut studio, &ctx);
    assert!(studio.png_frame().is_some());
    studio.fast_preview = true;
    assert!(studio.png_frame().is_none());
    studio.schedule(64, 48);
    assert!(studio.png_frame().is_none());
    wait_for_image(&mut studio, &ctx);
    assert_eq!(studio.png_frame().unwrap().size, [64, 48]);
    Arc::get_mut(studio.displayed.as_mut().unwrap())
        .unwrap()
        .preview = true;
    assert!(studio.png_frame().is_none());
}

#[test]
fn png_retains_displayed_pixels_and_time_while_new_colours_are_pending() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("frame.png");
    studio.timeline.preview = true;
    studio.timeline.position = Position::START;
    studio.schedule(48, 36);
    wait_for_image(&mut studio, &ctx);
    let shown = studio.png_frame().unwrap().clone();
    studio.colours.brightness = 0.;
    studio.needs_colour = true;
    studio.update_texture(&ctx);
    assert!(studio.colour_worker.busy);
    studio.start_png(studio.png_frame().unwrap().clone(), path.clone());
    studio.timeline.position = Position::END;
    studio.schedule(48, 36);
    assert_eq!(studio.displayed.as_ref().unwrap().time, Some(0.));
    wait_for_image(&mut studio, &ctx);
    finish_png(&mut studio, &ctx);
    let current = studio.png_frame().unwrap();
    assert_eq!(
        current.time,
        Some(studio.video_timing().seconds_at(Position::END))
    );
    assert_ne!(shown.rgba, current.rgba);
    assert_eq!(image::open(&path).unwrap().to_rgba8().as_raw(), &shown.rgba);
}

#[test]
fn failed_png_is_visible_alongside_project_and_video_notifications() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    studio.schedule(32, 24);
    wait_for_image(&mut studio, &ctx);
    studio.project_files.status = "Opened test.mandelbrot".into();
    studio.video_status = "Encoding".into();
    studio.project_files.autosave_error = Some("Autosave error".into());
    let dir = tempfile::tempdir().unwrap();
    let blocked = dir.path().join("blocked");
    std::fs::write(&blocked, b"obstacle").unwrap();
    studio.start_png(
        studio.png_frame().unwrap().clone(),
        blocked.join("frame.png"),
    );
    finish_png(&mut studio, &ctx);
    assert!(studio.png_status.starts_with("Couldn't save PNG"));
    let output = headless(&ctx, egui::RawInput::default(), |ui| studio.messages(ui));
    for expected in [
        "Couldn't save PNG",
        "Opened test.mandelbrot",
        "Encoding",
        "Autosave error",
    ] {
        assert!(output.shapes.iter().any(|entry| matches!(&entry.shape,egui::Shape::Text(text) if text.galley.job.text.starts_with(expected))),"{expected}");
    }
}

#[test]
fn coordinate_drafts_survive_scene_changes_recovery_and_undo() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("autosave.mandelbrot");
    s.project_files.recovery = Some(path.clone());
    s.coordinate_re = "0.12345678901234567890123456e-".into();
    s.coordinate_dirty = true;
    let prior = s.project_snapshot();
    assert!(s.project_files.is_dirty(&prior));
    s.preset("Seahorse valley");
    assert!(s.coordinate_dirty);
    s.project_files.observe(s.project_snapshot(), false, &ctx);
    s.project_files.flush();
    s.apply_project(Project::read(&path).unwrap()).unwrap();
    assert_eq!(s.coordinate_re, "0.12345678901234567890123456e-");
    assert!(s.coordinate_dirty);
    let after = s.project_snapshot();
    s.history.observe(prior.clone(), &after, false);
    s.restore_edit(true);
    assert!(s.project_snapshot() == prior);
    s.restore_edit(false);
    assert!(s.project_snapshot() == after);
}

#[test]
fn project_edits_coalesce_and_restoring_preserves_camera_and_colour() {
    let mut s = Studio::with_context(&egui::Context::default());
    let prior = s.project_snapshot();
    s.formula.load(Some(JULIA.settings()));
    s.video_start = Some(deep_preset());
    s.colours.brightness = 0.27;
    let intermediate = s.project_snapshot();
    s.history.observe(prior.clone(), &intermediate, true);
    s.colours.brightness = 0.43;
    s.timeline.tracks.set_key("a", Position::END, 0.75).unwrap();
    let after = s.project_snapshot();
    s.history.observe(intermediate, &after, false);
    s.restore_edit(true);
    assert!(s.project_snapshot() == prior);
    assert!(!s.history.can_undo());
    s.restore_edit(false);
    assert!(s.project_snapshot() == after);
}

#[test]
fn frozen_phase_is_shared_by_project_preset_and_video() {
    let mut s = Studio::with_context(&egui::Context::default());
    let d = tempfile::tempdir().unwrap();
    s.preset_store = Some(d.path().join("presets.json"));
    s.preset_name = "Frozen".into();
    s.animate = true;
    s.animation_speed = 0.;
    s.colour_motion = 0.25;
    let visible = s.image_colours().phase;
    s.freeze_phase();
    s.save_user_preset();
    assert_eq!(s.user_presets.last().unwrap().colours.phase, visible);
    let file = d.path().join("palette.mandelbrot");
    s.project_snapshot().write(&file).unwrap();
    s.apply_project(Project::read(&file).unwrap()).unwrap();
    assert_eq!(visible, s.image_colours().phase);
    assert_eq!(
        visible,
        s.video_request(None).frame_colours(Position::START).phase
    );
}

#[test]
fn formula_change_waits_for_mapping_and_rejects_duplicate_targets() {
    let mut s = Studio::with_context(&egui::Context::default());
    s.formula.load(Some(JULIA.settings()));
    s.timeline.tracks.set_key("a", Position::END, 0.34).unwrap();
    s.timeline
        .tracks
        .set_key("b", Position::START, 0.9)
        .unwrap();
    let phoenix = crate::formula::EXAMPLES[5].settings();
    s.replace_formula(phoenix.clone(), None);
    assert!(s.mapping.is_some());
    assert_eq!(s.formula.draft().recurrence, JULIA.settings().recurrence);
    let targets = [Some("a".into()), Some("a".into())];
    assert!(
        s.timeline
            .tracks
            .remapped(&targets, &phoenix.parameters)
            .is_err()
    );
    let tracks = s
        .timeline
        .tracks
        .remapped(&[None, Some("a".into())], &phoenix.parameters)
        .unwrap();
    assert_eq!(
        tracks.track("a").unwrap().sample(Position::START),
        Some(0.9)
    );
    assert!(tracks.track("b").is_none());
}

#[test]
fn empty_draft_and_ordinary_resume_name_are_handled_separately() {
    let mut s = Studio::with_context(&egui::Context::default());
    s.video_options.output = "  ".into();
    assert!(s.video_request(None).make_draft().is_err());
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("settings.json"), "{}").unwrap();
    let file = folder.path().join("resume.mandelbrot");
    s.project_files
        .save(file.clone(), &s.project_snapshot())
        .unwrap();
    assert!(!crate::project::is_checkpoint(&file));
}

#[test]
fn pause_before_setup_does_not_promise_a_checkpoint() {
    let mut s = Studio::with_context(&egui::Context::default());
    let dir = tempfile::tempdir().unwrap();
    s.video_options.output = dir.path().join("clip.mp4").to_string_lossy().into_owned();
    s.video_options.checkpoints = true;
    let control = Arc::new(VideoControl::new());
    control.cancel();
    let result = video::export(
        &s.video_request(None),
        Some(&s.project_snapshot()),
        control.clone(),
        |_| {},
    );
    assert!(result.is_err());
    assert!(!control.checkpoint_ready.load(Ordering::Acquire));
    assert!(!dir.path().join("clip.mp4.frames").exists());
}
#[test]
fn stationary_pointer_does_not_run_away() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    let draw = |s: &mut Studio, events| {
        headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(300., 900.),
                )),
                events,
                ..Default::default()
            },
            |ui| s.explore(ui),
        )
    };
    let out = draw(&mut s, vec![]);
    let rail = out
        .shapes
        .iter()
        .find_map(|item| match &item.shape {
            egui::Shape::Rect(rr) if rr.rect.width() > 220. && rr.rect.height() < 15. => {
                Some(rr.rect)
            }
            _ => None,
        })
        .unwrap();
    let p = egui::pos2(rail.right() - 2., rail.center().y);
    let _ = draw(
        &mut s,
        vec![
            egui::Event::PointerMoved(p),
            egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let mut values = vec![s.view.zoom];
    for _ in 0..5 {
        let _ = draw(&mut s, vec![]);
        values.push(s.view.zoom);
    }
    assert!(
        values[0] > 0. && values.iter().all(|v| *v == values[0]),
        "{values:?}"
    );
}

#[test]
fn drawing_formula_slider_preserves_every_bit() {
    let ctx = egui::Context::default();
    let mut settings = JULIA.settings();
    settings.parameters[0].value = 0.06153321963249919;
    let mut editor = FormulaEditor::default();
    editor.load(Some(settings));
    let initial = editor.parameters()[0].value;
    let _ = headless(&ctx, egui::RawInput::default(), |ui| {
        editor.show(ui);
    });
    assert_eq!(initial.to_bits(), editor.parameters()[0].value.to_bits());
}

#[test]
fn menus_fit_the_minimum_window_and_remapping_can_be_cancelled() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.formula.load(Some(JULIA.settings()));
    s.timeline
        .tracks
        .set_key("b", Position::START, 0.9)
        .unwrap();
    s.replace_formula(crate::formula::EXAMPLES[5].settings(), None);
    let draw = |studio: &mut Studio, events| {
        headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(850., 600.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                studio.toolbar(ui);
                studio.show_mapping(&ctx);
            },
        )
    };
    let _ = draw(&mut s, vec![]);
    let output = draw(&mut s, vec![]);
    let mut labels = Vec::new();
    for item in output.shapes {
        if let egui::Shape::Text(text) = item.shape {
            labels.push((
                text.galley.job.text.clone(),
                text.pos.x,
                text.pos.x + text.galley.rect.width(),
            ));
        }
    }
    for label in ["Edit", "Inspect", "Export video", "Apply mapping", "Cancel"] {
        assert!(
            labels
                .iter()
                .any(|(s, x, right)| s == label && *x >= 0. && *right <= 850.),
            "{label} {labels:?}"
        );
    }
    let _ = draw(
        &mut s,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }],
    );
    assert!(s.mapping.is_none());
    assert_eq!(s.formula.draft().recurrence, JULIA.settings().recurrence);
}

#[test]
fn project_remembers_the_reverse_pass_and_gallery_does_not_follow_it() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("loop.mandelbrot");
    studio.video_options.repeat_count = 3;
    studio.video_options.ping_pong = true;
    studio.video_options.fps = 8;
    studio.video_options.seconds = 1.0;
    studio.timeline.open = true;
    studio.timeline.preview = true;
    studio.timeline.set_repeats(&studio.video_options);
    let timing = studio.video_timing();
    studio.timeline.position = timing.position(3);
    studio.timeline.restore_repeat_frame(timing, Some(25));
    let snapshot = studio.project_snapshot();
    assert_eq!(snapshot.repeat_frame, Some(25));
    snapshot.write(&path).unwrap();
    let mut loaded = Studio::with_context(&ctx);
    loaded.gallery.open = true;
    loaded.open_project(path, false);
    assert!(!loaded.gallery.open && !loaded.gallery.reopen());
    assert_eq!(loaded.timeline.output_frame(timing), 25);
    assert_eq!(loaded.timeline.preview_position(timing), timing.position(3));
    assert!(!loaded.project_files.is_dirty(&loaded.project_snapshot()));
}

#[test]
fn failed_project_write_preserves_draft_and_camera() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("camera.mandelbrot");
    studio
        .project_files
        .save(path.clone(), &studio.project_snapshot())
        .unwrap();
    let original = studio.view.re.clone();
    studio.coordinate_re = "0.12345678901234567890123456".into();
    studio.coordinate_dirty = true;
    let mut another = Project::read(&path).unwrap();
    another.scene.iterations += 1;
    another.write(&path).unwrap();
    assert!(!studio.save_project(false));
    assert_eq!(studio.view.re, original);
    assert!(studio.coordinate_dirty);
    assert_eq!(studio.coordinate_re, "0.12345678901234567890123456");
}

#[test]
fn delete_preset_confirmation_does_not_discard_project_edits() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("presets.json");
    studio.preset_store = Some(file.clone());
    studio.preset_name = "Coral".to_string();
    studio.save_user_preset();
    studio.iterations = 1200;
    assert!(!studio.confirm_change(Departure::DeletePreset(0)));
    studio.resolve_prompt(&ctx, Decision::Cancel);
    assert_eq!(presets::load(&file).unwrap().len(), 1);
    assert!(!studio.confirm_change(Departure::DeletePreset(0)));
    studio.resolve_prompt(&ctx, Decision::Discard);
    assert!(presets::load(&file).unwrap().is_empty());
    assert_eq!(studio.iterations, 1200);
    assert!(studio.project_files.is_dirty(&studio.project_snapshot()));
}

#[test]
fn high_colour_speed_survives_video_window_redraw() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    studio.video_options.colour_speed = 0.85;
    let _ = headless(&ctx, egui::RawInput::default(), |ui| {
        studio.video_controls(ui)
    });
    assert_eq!(studio.video_options.colour_speed, 0.85);
}

#[test]
fn timeline_fade_matches_opening_pixels_and_survives_project_save() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    studio.iterations = 64;
    studio.timeline.open = true;
    studio.timeline.preview = true;
    studio.video_options.fps = 24;
    studio.video_options.repeat_count = 3;
    studio.video_options.fit_duration(10.0);
    studio.video_options.zoom_change = 1.5;
    studio.video_options.blend_frames = 10;
    studio.timeline.set_repeats(&studio.video_options);
    studio.schedule(96, 64);
    wait_for_image(&mut studio, &ctx);
    let start = studio.displayed.clone().unwrap();
    studio.timeline.position = Position::END;
    studio.schedule(96, 64);
    wait_for_image(&mut studio, &ctx);
    assert!(start.rgba == studio.displayed.as_ref().unwrap().rgba);
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("loop.mandelbrot");
    studio.project_snapshot().write(&project).unwrap();
    let saved = Project::read(&project).unwrap();
    assert_eq!(saved.video.blend_frames, 10);
    assert_eq!(saved.video.output_frames(), 240);
}

#[test]
fn idle_duration_slider_keeps_fractional_frame_grid() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    studio.video_options.repeat_count = 3;
    studio.video_options.fps = 29;
    studio.video_options.fit_duration(10.0);
    let saved = studio.video_options.seconds;
    for _ in 0..3 {
        let _ = headless(&ctx, egui::RawInput::default(), |ui| {
            studio.video_controls(ui)
        });
    }
    assert_eq!(studio.video_options.seconds, saved);
    assert_eq!(studio.video_options.output_frames(), 291);
}

#[test]
fn conflicting_coordinates_cannot_move_a_new_scene_during_save() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("saved.mandelbrot");
    studio.project_files.path = Some(path.clone());
    studio.coordinate_re = "0.3".into();
    studio.coordinate_dirty = true;
    studio.preset("Seahorse valley");
    let camera = studio.view.clone();
    assert!(!studio.save_project(false));
    assert!(!path.exists());
    assert!(!studio.apply_coordinate_inputs());
    assert_eq!(studio.view.re, camera.re);
    assert_eq!(studio.coordinate_re, "0.3");
    studio.sync_coordinates();
    assert!(studio.save_project(false));
    assert_eq!(
        Project::read(&path).unwrap().scene.real,
        camera.re.storage_decimal()
    );
}

#[test]
fn preview_navigation_is_clean_and_high_resolution_settings_round_trip() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.timeline.open = true;
    s.timeline.preview = true;
    assert!(!s.project_files.is_dirty(&s.project_snapshot()));
    s.quality = 2.;
    s.video_options.width = 7680;
    s.video_options.height = 4320;
    let project = s.project_snapshot();
    assert!(s.project_files.is_dirty(&project));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ultra.mandelbrot");
    s.project_files.save(path.clone(), &project).unwrap();
    let restored = Project::read(&path).unwrap();
    assert_eq!(restored.scene.quality, 2.);
    assert_eq!((restored.video.width, restored.video.height), (7680, 4320));
    assert!(restored.timeline_open && restored.timeline_preview);
}
#[test]
fn discard_clears_draft_on_successful_preset_load() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.user_presets = vec![s.project_snapshot().scene];
    s.coordinate_re = "0.31".into();
    s.coordinate_dirty = true;
    s.load_user_preset(0);
    assert!(s.prompt.is_some());
    s.resolve_prompt(&ctx, Decision::Discard);
    assert!(!s.coordinate_dirty && !s.coordinate_conflict);
    assert_ne!(s.coordinate_re, "0.31");
}
#[test]
fn undo_works_on_a_focused_track() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.formula.load(Some(JULIA.settings()));
    s.timeline.open = true;
    let before = s.project_snapshot();
    s.timeline
        .tracks
        .set_key("a", Position::START, 0.1)
        .unwrap();
    s.history.observe(before, &s.project_snapshot(), false);
    let draw = |s: &mut Studio, events| {
        headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(950., 350.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                s.history_shortcuts(&ctx);
                s.timeline
                    .show(ui, s.video_timing(), s.formula.parameters(), &s.colours);
            },
        )
    };
    let out = draw(&mut s, vec![]);
    let pos = out
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(t) if t.galley.job.text.starts_with("a ") => {
                Some(egui::pos2(400., t.pos.y + t.galley.rect.center().y))
            }
            _ => None,
        })
        .unwrap();
    for pressed in [true, false] {
        draw(
            &mut s,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    assert!(ctx.egui_wants_keyboard_input() && !ctx.text_edit_focused());
    let m = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    let undo = vec![
        egui::Event::ModifiersChanged(m),
        egui::Event::Key {
            key: egui::Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: m,
        },
    ];
    draw(&mut s, undo);
    assert!(!s.history.can_undo() && s.timeline.tracks.is_empty());
}

#[test]
fn undo_preserves_conflict_free_coordinate_draft() {
    let mut s = Studio::with_context(&egui::Context::default());
    s.coordinate_re = "0.31".into();
    s.coordinate_dirty = true;
    let before = s.project_snapshot();
    assert!(s.coordinates_resolved());
    s.iterations += 1;
    s.history
        .observe(before.clone(), &s.project_snapshot(), false);
    s.restore_edit(true);
    assert!(s.project_snapshot() == before);
    assert!(s.coordinates_resolved());
}

#[test]
fn old_projects_migrate_on_save_and_presets_are_isolated() {
    let dir = tempfile::tempdir().unwrap();
    let s = Studio::with_context(&egui::Context::default());
    let mut p = s.project_snapshot();
    p.scene.colours.camera.axes[0] = 61.;
    p.scene.colours.effects.enabled = true;
    p.scene.colours.effects.weights[1] = 0.5;
    let mut raw = serde_json::to_value(&p).unwrap();
    raw["version"] = 1.into();
    let file = dir.path().join("old.mandelbrot");
    std::fs::write(&file, serde_json::to_vec(&raw).unwrap()).unwrap();
    let (loaded, orig) = Project::read_version(&file).unwrap();
    assert_eq!(loaded.version, 1);
    loaded.save_checked(&file, Some(&orig)).unwrap();
    let saved = Project::read(&file).unwrap();
    assert_eq!(saved.version, 2);
    assert_eq!(saved.scene.colours, p.scene.colours);
    let old = dir.path().join("presets.json");
    let new = dir.path().join("presets-v2.json");
    let old_bytes = serde_json::to_vec(&[&p.scene]).unwrap();
    std::fs::write(&old, &old_bytes).unwrap();
    let presets = presets::load(&new).unwrap();
    assert_eq!(presets.len(), 1);
    presets::change(&new, presets::Change::Delete(&presets[0])).unwrap();
    assert!(presets::load(&new).unwrap().is_empty());
    assert_eq!(std::fs::read(old).unwrap(), old_bytes);
}

#[test]
fn animated_preset_owns_its_timing_and_clears_stale_captures() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Studio::with_context(&egui::Context::default());
    s.preset_store = Some(dir.path().join("test.json"));
    s.preset_name = "Movie".into();
    s.video_options.seconds = 5.;
    s.video_options.fps = 30;
    s.colours.camera.keys = vec![
        (Position::START, [0., 0., 1.]),
        (Position::END, [42., 12., 1.2]),
    ];
    s.colours.effects.keys = vec![(Position::START, [0.; 16]), (Position::END, [1.; 16])];
    s.save_user_preset();
    s.video_options.seconds = 1.;
    s.video_options.fps = 1;
    s.video_start = Some(deep_preset());
    s.video_end = Some(deep_preset_two());
    s.video_options.zoom_change = 12.;
    s.apply_user_preset(0);
    let req = s.video_request(None);
    assert_eq!(req.timing().frames(), 150);
    assert!(s.timeline.open && s.video_start.is_none() && s.video_end.is_none());
    assert_eq!((req.start.zoom, req.end.zoom), (0., 0.));
}

#[test]
fn precise_handles_are_independent_of_the_lens() {
    let mut s = Studio::with_context(&egui::Context::default());
    for rotation in [-90., 90.] {
        s.colours.camera.axes[..3].copy_from_slice(&[rotation, 43., 2.5]);
        for mut view in [View::default(), deep_preset()] {
            s.view = view.clone();
            s.drag_coordinate(true, 10.);
            assert_eq!(s.view.im, view.im);
            assert_ne!(s.view.re, view.re);
            view = s.view.clone();
            s.drag_coordinate(false, 10.);
            assert_eq!(s.view.re, view.re);
            assert_ne!(s.view.im, view.im);
        }
    }
}

#[test]
fn high_resolution_relative_formula_folds_chained_offsets() {
    let mut s = Studio::with_context(&egui::Context::default());
    s.view.re = Fixed::parse("516").unwrap();
    s.view.zoom = 10.;
    s.colours.camera.axes[2] = 3.;
    for (text, valid) in [
        ("z^2 + ((c-500)-16)*10000000000", true),
        ("z^2 + (c-500)*10000000000", false),
    ] {
        let mut settings = crate::formula::QUADRATIC.settings();
        settings.recurrence = text.into();
        s.formula.load(Some(settings));
        let mut req = s
            .video_request(s.formula.active().unwrap())
            .frame_request(Position::START);
        req.width = 16384;
        req.height = 16384;
        req.samples = 8;
        assert_eq!(req.check_precision().is_ok(), valid);
    }
}

#[test]
fn preflight_reports_first_bad_lens_key_before_launching_encoder() {
    let mut s = Studio::with_context(&egui::Context::default());
    s.formula.load(Some(crate::formula::QUADRATIC.settings()));
    s.view.re = Fixed::parse("10000").unwrap();
    s.view.zoom = 9.;
    s.samples = 8;
    let dir = tempfile::tempdir().unwrap();
    s.video_options.output = dir
        .path()
        .join("preview.mp4")
        .to_string_lossy()
        .into_owned();
    s.video_options.ffmpeg = "must-not-run".into();
    s.video_options.width = 64;
    s.video_options.height = 64;
    s.video_options.fps = 5;
    s.video_options.seconds = 1.;
    s.colours.camera.recorded = true;
    s.colours.camera.keys = vec![
        (Position::START, [0., 0., 1.]),
        (Position::from_fraction(0.25), [0., 0., 2.]),
        (Position::END, [0., 0., 1.]),
    ];
    let req = s.video_request(s.formula.active().unwrap());
    let problem = video::Preflight::check(&req, &VideoControl::new())
        .err()
        .unwrap();
    assert!(
        problem.contains("Source frame 2") && problem.contains("overlap"),
        "{problem}"
    );
}

#[test]
fn spin_repeats_without_duplicate_endpoints_and_draft_keeps_the_clock() {
    let mut s = Studio::with_context(&egui::Context::default());
    s.colours.camera.animate = true;
    s.colours.camera.axes = [0., 0., 1., 0., 0., 0., 1., 1.];
    s.video_options.fps = 5;
    s.video_options.seconds = 1.;
    s.video_options.repeat_count = 2;
    s.video_options.colour_speed = 0.;
    s.video_options.width = 128;
    s.video_options.height = 72;
    let mut req = s.video_request(None);
    let t = req.timing();
    let image = |index| {
        req.pixels(
            t.position(req.options.repeats().source(t, index)),
            &VideoControl::new(),
        )
        .unwrap()
        .0
    };
    assert!(image(4) != image(5));
    assert!(image(5) == image(0));
    req.options.fps = 60;
    req.options.seconds = 5.;
    req.colours.effects.enabled = true;
    req.colours.effects.levels[8] = 1.;
    req.colours.effects.levels[5] = 0.5;
    req.colours.effects.hold = 12;
    let mut draft = req.clone();
    draft.make_draft().unwrap();
    let pixels = |job: &VideoRequest| {
        let mut bytes = vec![128; 32 * 270 * 4];
        job.frame_colours(job.timing().position(job.options.fps))
            .effects
            .apply(&mut bytes, 32, 270, 0);
        bytes
    };
    assert_eq!(draft.options.fps, 15);
    assert!(pixels(&draft) == pixels(&req));
}

#[test]
#[ignore = "requires FFmpeg"]
fn damaged_resume_is_reported_and_backed_up_before_rebuilding() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Studio::with_context(&egui::Context::default());
    s.video_options.width = 64;
    s.video_options.height = 64;
    s.video_options.fps = 2;
    s.video_options.seconds = 1.;
    s.video_options.checkpoints = true;
    s.video_options.output = dir.path().join("movie.mp4").to_string_lossy().into_owned();
    let req = s.video_request(None);
    let snap = s.checkpoint_snapshot(&req).unwrap();
    let control = || Arc::new(VideoControl::new());
    video::export(&req, Some(&snap), control(), |_| {}).unwrap();
    std::fs::rename(dir.path().join("movie.mp4"), dir.path().join("result.mp4")).unwrap();
    let mut changed = req.clone();
    changed.colours.camera.axes[3] = 97.;
    assert!(
        video::scan_frames(&changed, &control())
            .unwrap()
            .contains("2 verified")
    );
    changed.colours.camera.animate = true;
    assert!(video::scan_frames(&changed, &control()).is_err());
    let path = dir.path().join("movie.mp4.frames/resume.mandelbrot");
    let lock = std::fs::File::options()
        .read(true)
        .write(true)
        .open(path.with_file_name("render.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let locked = video::Preflight::check(&req, &control()).unwrap();
    assert!(
        locked
            .problem
            .as_deref()
            .is_some_and(|e| e.contains("in use"))
    );
    drop(lock);
    let mut dormant = req.clone();
    dormant.colours.custom[0] = [75, 20, 105];
    assert!(
        video::scan_frames(&dormant, &control())
            .unwrap()
            .contains("2 verified")
    );
    dormant.colours.palette = Palette::Custom;
    assert!(video::scan_frames(&dormant, &control()).is_err());
    std::fs::write(&path, b"truncated").unwrap();
    let stop = control();
    let result = video::repair_with_progress(&req, &snap, &stop, |_, _| stop.cancel());
    assert!(result.is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"truncated");
    let scan = video::scan_frames(&req, &control()).unwrap();
    assert!(scan.contains("resume.mandelbrot") && scan.contains("2 verified"));
    let report = video::Preflight::check(&req, &control()).unwrap();
    assert!(report.repairable && report.problem.is_some());
    let mut mismatch = snap.clone();
    mismatch.scene.colours.brightness = 0.4;
    assert!(video::repair_resume(&req, &mismatch).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"truncated");
    let ctx = egui::Context::default();
    s.spawn_video(
        &ctx,
        VideoJob::Export,
        req.clone(),
        Some(snap.clone()),
        true,
        true,
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while s.active_video.is_some() {
        s.receive_video();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    let ready = s.checked.take().unwrap();
    assert!(ready.report.problem.is_none() && ready.report.cache.contains("Backup saved"));
    assert_eq!(s.video_progress, 1.);
    let backup = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "bak"))
        .unwrap();
    assert_eq!(std::fs::read(backup).unwrap(), b"truncated");
    assert!(
        video::Preflight::check(&req, &control())
            .unwrap()
            .problem
            .is_none()
    );
    assert!(Project::read(&path).is_ok());
    let mut reused = 0;
    video::export(&req, Some(&snap), control(), |p| reused = p.reused).unwrap();
    assert_eq!(reused, 2);
}

#[test]
fn twilight_example_opens_and_renders_both_animation_lanes() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    let project = Project::read(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/Twilight.mandelbrot"),
    )
    .unwrap();
    assert_eq!(project.version, crate::project::VERSION);
    studio.apply_project(project).unwrap();
    assert!(studio.timeline.open && studio.timeline.preview);
    assert_eq!(studio.colours.camera.keys.len(), 3);
    assert_eq!(studio.colours.effects.keys.len(), 3);
    for w in [850., 1440.] {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(w, 600.),
            )),
            ..Default::default()
        };
        let out = headless(&ctx, raw, |ui| studio.timeline_panel(ui));
        for name in ["Camera", "Effects"] {
            assert!(out.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.job.text==name && t.pos.y<600.)),"Missing {name}");
        }
    }
    let mut req = studio.video_request(None);
    req.backend = Backend::Cpu;
    req.options.width = 128;
    req.options.height = 72;
    let pixels = |p| req.pixels(p, &VideoControl::new()).unwrap().0;
    assert!(pixels(Position::START) != pixels(Position::from_fraction(0.5)));
}

#[test]
fn pan_controls_snap_both_ways_to_exact_deep_rotated_origin() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    studio.view.zoom = 186.;
    studio.colours.camera.axes[..3].copy_from_slice(&[73., -21., 1.3]);
    let origin = studio.view.clone();
    for horizontal in [true, false] {
        let draw = |s: &mut Studio, events| {
            let mut centre = egui::Pos2::ZERO;
            headless(
                &ctx,
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.spacing_mut().slider_width = 280.;
                    let left = ui.cursor().left();
                    s.pan_control(ui, horizontal);
                    centre = egui::pos2(left + 140., ui.min_rect().bottom() - 8.);
                },
            );
            centre
        };
        let rail = draw(&mut studio, vec![]);
        let point = |x| rail + egui::vec2(x, 0.);
        let press = |pressed, x| egui::Event::PointerButton {
            pos: point(x),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        draw(
            &mut studio,
            vec![egui::Event::PointerMoved(point(0.)), press(true, 0.)],
        );
        for x in [-85., 25., 25., 70., -2.] {
            draw(&mut studio, vec![egui::Event::PointerMoved(point(x))]);
            let centred = studio.view.re == origin.re && studio.view.im == origin.im;
            assert_eq!(
                centred,
                x.abs() < 30.,
                "axis {horizontal} x {x} rail {rail:?}"
            );
        }
        draw(&mut studio, vec![press(false, -2.)]);
        assert!(studio.pan_drag.is_none());
        assert_eq!(studio.pan_offsets(), [0., 0.]);
        assert_eq!(studio.view.re, origin.re);
        assert_eq!(studio.view.im, origin.im);
        // A release away from the middle commits the offset.
        draw(
            &mut studio,
            vec![egui::Event::PointerMoved(point(0.)), press(true, 0.)],
        );
        draw(&mut studio, vec![egui::Event::PointerMoved(point(80.))]);
        let moved = studio.view.clone();
        draw(&mut studio, vec![press(false, 80.)]);
        assert_eq!(studio.view.re, moved.re);
        assert_eq!(studio.view.im, moved.im);
        assert_ne!(moved.re, origin.re);
        assert!(studio.pan_drag.is_none());
        studio.view = origin.clone();
    }
}

#[test]
fn sharp_zoom_first_result_is_detailed_fast_still_refines() {
    let ctx = egui::Context::default();
    let mut studio = Studio::with_context(&ctx);
    studio.backend = Backend::Cpu;
    studio.view.zoom = 9.1;
    studio.iterations = 32;
    studio.canvas_size = Some([1825, 375]);
    studio.zoom_from_centre(0.1);
    assert!(!studio.appearance.fast_motion);
    studio.schedule(1920, 1080);
    assert_eq!(
        studio.still.source.as_ref().unwrap().request.camera_aspect,
        Some(1825. / 375.)
    );
    let (sharp, _) = studio
        .receiver
        .recv_timeout(Duration::from_secs(15))
        .unwrap();
    assert_eq!(
        (sharp.width, sharp.height, sharp.preview),
        (1920, 1080, false)
    );
    studio.appearance.fast_motion = true;
    studio.schedule(800, 450);
    let (coarse, _) = studio
        .receiver
        .recv_timeout(Duration::from_secs(10))
        .unwrap();
    assert_eq!(
        (coarse.width, coarse.height, coarse.preview),
        (256, 144, true)
    );
    let (full, _) = studio
        .receiver
        .recv_timeout(Duration::from_secs(10))
        .unwrap();
    assert_eq!((full.width, full.height, full.preview), (800, 450, false));
}

#[test]
fn old_gallery_choices_preserve_new_camera_and_effect_tracks() {
    let mut s = Studio::with_context(&egui::Context::default());
    let scene = s.gallery_scene().unwrap();
    s.colours.camera.keys.push((Position::START, [40., 0., 1.]));
    s.colours.camera.recorded = true;
    s.colours.effects.keys.push((Position::END, [0.25; 16]));
    s.colours.effects.recorded = true;
    s.video_start = Some(View {
        zoom: 113.,
        ..Default::default()
    });
    s.apply_gallery_choice(GalleryChoice {
        scene,
        seed: 1,
        number: 1,
        strength: 0.2,
    });
    assert!(s.colours.camera.recorded && s.colours.effects.recorded);
    assert_eq!(s.colours.camera.keys.len(), 1);
    assert_eq!(s.colours.effects.keys.len(), 1);
    assert!(s.video_start.is_none());
    assert!(
        s.video_request(s.formula.active().unwrap())
            .camera_within_formula_limit()
    );
}

#[test]
#[ignore = "allocates an 8K texture and colour buffers"]
fn eight_k_preview_on_a_small_window_retains_full_export_sampling() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.backend = Backend::Gpu;
    s.iterations = 64;
    s.samples = 8;
    s.preview_width = Some(7680);
    s.video_follow_live = true;
    let frame = |s: &mut Studio| {
        headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(960., 650.),
                )),
                max_texture_side: Some(8192),
                ..Default::default()
            },
            |ui| s.canvas(ui),
        )
    };
    frame(&mut s);
    assert_eq!(s.render_size, (7680, 4320));
    let until = Instant::now() + Duration::from_secs(50);
    while s.displayed.is_none() {
        s.receive();
        s.update_texture(&ctx);
        assert!(Instant::now() < until, "{}", s.status);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(s.texture.as_ref().unwrap().resolution(), [7680, 4320]);
    assert_eq!(s.png_frame().unwrap().size, [7680, 4320]);
    assert_eq!(s.rendered.as_ref().unwrap().samples, 1);
    assert_eq!(s.still.source.as_ref().unwrap().request.samples, 8);
    assert_eq!(s.video_request(None).options.samples, 8);
    assert_eq!(s.canvas_size, Some([7680, 4320]));
    s.timeline.preview = true;
    s.video_options.width = 1080;
    s.video_options.height = 1920;
    frame(&mut s);
    assert_eq!(s.render_size, (2430, 4320));
    assert_eq!(
        s.still.source.as_ref().unwrap().request.camera_aspect,
        Some(9. / 16.)
    );
}

#[test]
fn formula_offsets_cancel_before_rounding_or_use_a_safe_processor() {
    let mut s = Studio::with_context(&egui::Context::default());
    let mut job = |rule: &str| {
        let mut settings = crate::formula::QUADRATIC.settings();
        settings.recurrence = rule.into();
        s.formula.load(Some(settings));
        let mut req = s
            .video_request(s.formula.active().unwrap())
            .frame_request(Position::START);
        req.width = 160;
        req.height = 96;
        req.max_iterations = 128;
        req
    };
    let cpu =
        |q: &RenderRequest| fractal::render_on(Backend::Cpu, q, &AtomicU64::new(1), false).unwrap();
    let expected = cpu(&job("z^2+c"));
    let folded = job("z^2+((c+1000000000000000000)-1000000000000000000)");
    assert_eq!(cpu(&folded).values, expected.values);
    let q = job("z^2+complex(abs(re(c+100000000))-100000000,im(c))");
    q.check_precision().unwrap();
    let safe = fractal::render_on(Backend::Gpu, &q, &AtomicU64::new(1), false).unwrap();
    assert!(safe.renderer.contains("intermediate formula offset"));
    assert_eq!(safe.values, cpu(&q).values);
    let bad = job("z^2+complex(abs(re(c+1000000000000000000))-1000000000000000000,im(c))");
    assert!(bad.check_precision().is_err());
    for offset in ["z", "prev", "c+n"] {
        let req = job(&format!(
            "complex(abs(re({offset}+100000000))-100000000,im(z))^2+c"
        ));
        assert!(req.formula.as_ref().unwrap().loses_offset(
            req.sample_spacing(),
            f64::from(f32::EPSILON),
            128
        ));
    }
    let risky = job("complex(abs(re(z+1000000000000000000))-1000000000000000000,im(z))^2+c");
    assert!(risky.check_precision().is_err());
    let folded = job("z^2+c+(1000000000000000001-1000000000000000000)");
    let exact = job("z^2+c+1");
    assert_eq!(cpu(&folded).values, cpu(&exact).values);
    assert_eq!(
        folded.formula.unwrap().gpu_program().unwrap().0,
        exact.formula.unwrap().gpu_program().unwrap().0
    );
}
#[test]
fn focal_path_handles_deep_offsets_reverse_and_legacy_projects() {
    let mut s = Studio::with_context(&egui::Context::default());
    s.video_options.fps = 30;
    s.video_options.seconds = 5.;
    let mut q = s.video_request(None);
    q.end.re = Fixed::parse("-0.743").unwrap();
    q.end.zoom = 10.;
    let step = q.centre_step(148);
    let peak = q.peak_step();
    let mut old = serde_json::to_value(&q.options).unwrap();
    old.as_object_mut().unwrap().remove("focal_path");
    q.options = serde_json::from_value(old).unwrap();
    assert!(!q.options.focal_path);
    let legacy = q.centre_step(148);
    println!("Last step legacy {legacy}, focal {step}, peak {peak:?}");
    assert!(legacy > 1e8 && step < 1. && peak.0 < 50.);
    q.options.focal_path = true;
    q.end.zoom = 180.;
    let a = q.camera_view(0.99609375);
    assert_ne!(a.re, q.end.re);
    std::mem::swap(&mut q.start, &mut q.end);
    let b = q.camera_view(0.00390625);
    assert_eq!(a.re, b.re);
    assert_eq!(a.zoom, b.zoom);
    assert_eq!(q.camera_view(0.).re, q.start.re);
    assert_eq!(q.camera_view(1.).re, q.end.re);
}
#[test]
fn project_and_png_writes_do_not_touch_checkpoints() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("movie.mp4.frames");
    std::fs::create_dir(&folder).unwrap();
    for name in [
        "frame-00000.png",
        "FRAME-12345.CRC",
        "settings.json",
        "render.lock",
        "resume.mandelbrot",
        "resume-original-a.bak",
    ] {
        let path = folder.join(name);
        std::fs::write(&path, b"keep").unwrap();
        assert!(s.project_snapshot().save_checked(&path, None).is_err());
        s.write_png(path.clone(), |p| {
            std::fs::write(p, b"unexpected").map_err(|e| e.to_string())
        });
        finish_png(&mut s, &ctx);
        assert_eq!(std::fs::read(&path).unwrap(), b"keep");
    }
}
#[test]
fn maximum_length_project_filename_saves_and_replaces() {
    let dir = tempfile::tempdir().unwrap();
    let name = format!("{}.mandelbrot", "p".repeat(244));
    assert_eq!(name.len(), 255);
    let path = dir.path().join(name);
    let s = Studio::with_context(&egui::Context::default());
    let mut project = s.project_snapshot();
    let old = project.save_checked(&path, None).unwrap();
    project.scene.iterations = 1234;
    project.save_checked(&path, Some(&old)).unwrap();
    assert_eq!(Project::read(&path).unwrap().scene.iterations, 1234);
    assert!(project.save_checked(&path, Some(&old)).is_err());
}

#[test]
#[ignore = "requires FFmpeg"]
fn long_publication_paths() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Studio::with_context(&egui::Context::default());
    s.video_options.width = 64;
    s.video_options.height = 64;
    s.video_options.fps = 2;
    s.video_options.seconds = 1.;
    s.backend = Backend::Cpu;
    for (file_len, checkpoints) in [(240, true), (245, false), (20, true)] {
        let file = dir.path().join(format!("{}.mp4", "X".repeat(file_len)));
        s.video_options.output = file.to_string_lossy().into_owned();
        s.video_options.checkpoints = checkpoints;
        let req = s.video_request(None);
        let snap = s.checkpoint_snapshot(&req);
        let check = video::Preflight::check(&req, &VideoControl::new());
        assert!(check.as_ref().unwrap().problem.is_none());
        println!(
            "file length {} checkpoints {} preflight {:?}",
            file.to_string_lossy().len(),
            checkpoints,
            check.map(|r| r.problem)
        );
        let rendered = video::export(&req, snap.as_ref(), Arc::new(VideoControl::new()), |_| {});
        assert!(rendered.is_ok(), "{rendered:?}");
        assert!(file.exists());
        println!("export {:?}", rendered.map(|_| "ok"));
    }
    let png = dir.path().join(format!("{}.png", "M".repeat(240)));
    s.write_png(png.clone(), |dest| {
        std::fs::write(dest, b"ok").map_err(|e| e.to_string())
    });
    finish_png(&mut s, &egui::Context::default());
    assert!(png.exists(), "{}", s.png_status);
    println!("long PNG exists {} status {}", png.exists(), s.png_status);
}
#[test]
#[ignore = "requires FFmpeg"]
fn repair_preserves_concurrent_project() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Studio::with_context(&egui::Context::default());
    s.video_options.width = 64;
    s.video_options.height = 64;
    s.video_options.fps = 2;
    s.video_options.seconds = 1.;
    s.backend = Backend::Cpu;
    s.video_options.checkpoints = true;
    let output = dir.path().join("movie.mp4");
    s.video_options.output = output.to_string_lossy().into_owned();
    let req = s.video_request(None);
    let snap = s.checkpoint_snapshot(&req).unwrap();
    video::export(&req, Some(&snap), Arc::new(VideoControl::new()), |_| {}).unwrap();
    let path = dir.path().join("movie.mp4.frames/resume.mandelbrot");
    let mut damaged = serde_json::to_vec(&snap).unwrap();
    damaged[0] = b'X';
    std::fs::write(&path, &damaged).unwrap();
    let mut concurrent = snap.clone();
    concurrent.video.repeat_count = 7;
    let saved = video::repair_with_progress(&req, &snap, &VideoControl::new(), |copied, total| {
        if copied == total {
            std::fs::write(&path, serde_json::to_vec(&concurrent).unwrap()).unwrap();
            println!(
                "replaced by concurrent valid resume, repeats={}",
                Project::read(&path).unwrap().video.repeat_count
            );
        }
    });
    assert!(saved.is_err());
    assert_eq!(Project::read(&path).unwrap().video.repeat_count, 7);
    println!(
        "repair result {:?}, final repeat count {}",
        saved.map(|p| std::fs::read(p).unwrap() == damaged),
        Project::read(&path).unwrap().video.repeat_count
    );
}
#[test]
fn drafts_preserve_short_moves() {
    let mut s = Studio::with_context(&egui::Context::default());
    s.video_options.fps = 120;
    s.video_options.set_forward_frames(4);
    s.video_options.zoom_change = 10.;
    let mut req = s.video_request(None);
    println!(
        "timing full {} fps {} frames",
        req.options.fps,
        req.timing().frames()
    );
    req.make_draft().unwrap();
    assert_eq!(req.timing().frames(), 2);
    assert_eq!(req.frame_request(Position::END).view.zoom, 10.);
    println!(
        "timing draft {} fps {} frames; final zoom {}",
        req.options.fps,
        req.timing().frames(),
        req.frame_request(req.timing().position(req.timing().last_frame()))
            .view
            .zoom
    );
}

#[test]
fn sample_budget_after_rounding() {
    for blend in [true, false] {
        for samples in [2, 3, 4, 5, 6, 7, 8] {
            let mut max = (0, 0, 0, 0);
            for height in 1..=16384 {
                let (w, h) = still::preview_size(7680., height as f32, 7680, samples, blend);
                let bytes = w * h * 4 * samples * samples * if blend { 2 } else { 1 };
                if max.0 < bytes {
                    max = (bytes, w, h, height);
                }
            }
            assert!(max.0 <= 384 << 20);
            println!(
                "samples={samples}, blend={blend}, budget={}, max={max:?}",
                384 << 20
            );
        }
    }
}
#[test]
fn rejects_stale_tile_colours() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.view.zoom = 10.;
    s.backend = Backend::Cpu;
    s.samples = 1;
    s.colours.interior = [12, 12, 12];
    s.schedule(1400, 800);
    let g = s.generation.load(Ordering::Relaxed);
    s.colours.interior = [190, 190, 190];
    s.needs_colour = true;
    let deadline = Instant::now() + Duration::from_secs(5);
    while s.rendering && Instant::now() < deadline {
        s.receive();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(s.rendered.is_some());
    let mut out = ctx.run_ui(Default::default(), |ui| {
        s.tiles
            .paint(ui, ui.max_rect(), g, false, &s.colours, s.library.vision)
    });
    let mut count = 0;
    for (_, t) in out.textures_delta.set.drain() {
        let egui::ImageData::Color(im) = &t[0].image;
        if im.resolution()[0] == 1400 {
            println!("tile_color={:?} size={:?}", im.pixels()[0], im.resolution());
            count += 1;
        }
    }
    s.update_texture(&ctx);
    wait_for_image(&mut s, &ctx);
    assert_eq!(count, 0);
    println!(
        "tiles={count}, final={:?}",
        &s.displayed.as_ref().unwrap().rgba[..4]
    );
}

#[cfg(test)]
mod preview5_export {
    use super::*;
    #[test]
    fn stretched_short_draft_stays_within_original_effect_clock() {
        let mut s = Studio::with_context(&egui::Context::default());
        s.video_options.fps = 120;
        s.video_options.set_forward_frames(4);
        s.colours.effects.enabled = true;
        s.colours.effects.levels[5] = 1.;
        let mut req = s.video_request(None);
        let last = req.timing().last_frame();
        req.make_draft().unwrap();
        let frame = req.frame_colours(Position::END).effects.frame;
        assert!(
            frame <= last,
            "draft uses source frame {frame}, last is {last}"
        );
    }
    #[test]
    fn reduced_rate_draft_preserves_forward_loop_closure() {
        let mut s = Studio::with_context(&egui::Context::default());
        s.video_options.fps = 120;
        s.video_options.set_forward_frames(120);
        s.video_options.blend_frames = 3;
        s.video_options.repeat_count = 2;
        let mut req = s.video_request(None);
        assert_eq!(req.options.blend_weight(req.timing().last_frame()), 1.);
        req.make_draft().unwrap();
        assert_eq!(req.options.blend_weight(req.timing().last_frame()), 1.);
    }
}

#[cfg(test)]
mod preview5_formula {
    use super::*;
    fn make(seed: &str, recurrence: &str, radius: f64) -> RenderRequest {
        let mut settings = crate::formula::QUADRATIC.settings();
        settings.seed = seed.into();
        settings.recurrence = recurrence.into();
        settings.escape_radius = radius;
        let p = settings.compile().unwrap();
        RenderRequest {
            camera_aspect: None,
            generation: 1,
            view: View::default(),
            formula: Some(settings.snapshot(&p)),
            width: 101,
            height: 101,
            max_iterations: 8,
            samples: 1,
        }
    }
    #[test]
    fn folded_decimal_sum_retains_anchor_when_panning() {
        let sample = |anchor: &str| {
            let mut q = make(&format!("(c-({anchor}))*1e11"), "z", 1.);
            q.view.re = Fixed::parse("999999.1").unwrap();
            q.view.zoom = 10.;
            q.check_precision().unwrap();
            let field = fractal::render(&q, &AtomicU64::new(1), false).unwrap();
            field.values[5100]
        };
        assert_eq!(sample("999999.1"), sample("999999+0.1"));
    }
    #[test]
    fn constant_recurrence_bailout_needs_safe_gpu_path() {
        let q = make("0", "1.50000001", 1.5);
        let cpu = fractal::render(&q, &AtomicU64::new(1), false).unwrap();
        assert!(cpu.values.iter().all(|x| *x >= 0.));
        let formula = q.formula.as_ref().unwrap();
        if let Ok((source, _, radius_squared, _)) = formula.gpu_program() {
            let value = 1.50000001_f64 as f32;
            assert!(
                value * value > radius_squared,
                "GPU will stay interior, squared radius {radius_squared}, shader {source}"
            );
        }
    }
}

#[test]
fn preview5_pan_counts_movement_in_the_release_frame() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    let mut draw = |events| {
        headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(500., 400.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(400., 300.), egui::Sense::click_and_drag());
                s.navigate_canvas(&response, rect);
            },
        );
        s.pan_offsets()
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let a = egui::pos2(100., 100.);
    let b = egui::pos2(130., 100.);
    let c = egui::pos2(160., 115.);
    draw(vec![egui::Event::PointerMoved(a)]);
    draw(vec![button(a, true)]);
    let first = draw(vec![egui::Event::PointerMoved(b)]);
    assert!((first[0] + 0.1).abs() < 1e-10);
    let last = draw(vec![egui::Event::PointerMoved(c), button(c, false)]);
    assert!(
        (last[0] + 0.2).abs() < 1e-10 && (last[1] - 0.05).abs() < 1e-10,
        "release offsets {last:?}"
    );
}

#[test]
fn preview5_pan_rejected_at_limit_does_not_create_a_draft_conflict() {
    let mut s = Studio::with_context(&egui::Context::default());
    s.view.re = Fixed::parse("999999").unwrap();
    s.sync_coordinates();
    s.coordinate_re = "999998".into();
    s.coordinate_dirty = true;
    s.needs_render = false;
    let before = s.view.clone();
    s.pan_by(0.5, 0.);
    assert_eq!(s.view.re, before.re);
    assert_eq!(s.view.im, before.im);
    assert!(
        !s.coordinate_conflict,
        "Rejected drag created a false conflict"
    );
    assert!(!s.needs_render);
}

#[test]
fn preview5_pan_blur_cancels() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    let mut draw = |events: Vec<egui::Event>| {
        headless(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(500., 400.),
                )),
                focused: !events
                    .iter()
                    .any(|e| matches!(e, egui::Event::WindowFocused(false))),
                events,
                ..Default::default()
            },
            |ui| {
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(400., 300.), egui::Sense::click_and_drag());
                s.navigate_canvas(&response, rect);
            },
        );
        s.pan_offsets()
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let a = egui::pos2(100., 100.);
    let b = egui::pos2(130., 100.);
    let c = egui::pos2(160., 115.);
    draw(vec![egui::Event::PointerMoved(a)]);
    draw(vec![button(a, true)]);
    let first = draw(vec![egui::Event::PointerMoved(b)]);
    assert!((first[0] + 0.1).abs() < 1e-10);
    let last = draw(vec![
        egui::Event::WindowFocused(false),
        egui::Event::PointerMoved(c),
    ]);
    assert_eq!(first, last);
}
#[cfg(test)]
mod preview5_pointer {
    use super::*;
    use egui::{Pos2, Rect, vec2};
    #[test]
    fn preview5_path_release_counts() {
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
        let mid = studio.video_end.clone().unwrap();
        let last = to + vec2(25., 0.);
        draw(
            &mut studio,
            vec![egui::Event::PointerMoved(last), button(last, false)],
        );
        assert_ne!(
            studio.video_end.as_ref().unwrap().re,
            mid.re,
            "lost final 25 points on B"
        );
        assert_eq!(studio.video_start.as_ref().unwrap().re, before.re);
        assert_ne!(studio.video_end.as_ref().unwrap().re, before.re);
        assert_ne!(studio.video_end.as_ref().unwrap().im, before.im);
        assert_eq!(studio.view.re, before.re);
    }
}

#[cfg(test)]
mod preview5_project {
    use super::*;

    #[test]
    fn deep_pan_roundtrips_project_recovery_and_user_preset_without_transient_anchor() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.mandelbrot");
        let recovery = dir.path().join("r.mandelbrot");
        let presets_path = dir.path().join("p.json");
        s.view.zoom = 190.;
        s.colours.camera.axes[..3].copy_from_slice(&[73., -21., 1.3]);
        s.video_start = Some(s.view.clone());
        s.include_move = true;
        s.pan_by(0.25, -0.125);
        let moved = s.view.clone();
        let check = |s: &Studio| {
            assert_eq!(s.view.re, moved.re);
            assert_eq!(s.view.im, moved.im);
            assert_eq!(s.pan_offsets(), [0.; 2]);
            assert_ne!(s.video_start.as_ref().unwrap().re, moved.re);
        };
        s.project_files
            .save(path.clone(), &s.project_snapshot())
            .unwrap();
        assert!(!s.project_files.is_dirty(&s.project_snapshot()));
        s.preset_store = Some(presets_path.clone());
        s.preset_name = "audit pan".to_owned();
        s.save_user_preset();
        s.user_presets = crate::presets::load(&presets_path).unwrap();
        assert_eq!(s.user_presets.len(), 1, "{:?}", s.preset_error);
        s.project_files.recovery = Some(recovery.clone());
        s.coordinate_dirty = true;
        s.coordinate_re = "-1e".into();
        s.project_files.observe(s.project_snapshot(), false, &ctx);
        s.project_files.flush();
        s.project_files.recovery = None;
        s.pan_by(1., 1.);
        s.apply_project(Project::read(&recovery).unwrap()).unwrap();
        check(&s);
        assert!(s.coordinate_conflict && s.coordinate_dirty);
        assert_eq!(s.coordinate_re, "-1e");
        s.pan_by(1., 1.);
        s.apply_project(Project::read(&path).unwrap()).unwrap();
        check(&s);
        s.pan_by(1., 1.);
        s.apply_user_preset(0);
        check(&s);
    }

    #[test]
    fn undo_during_second_drag_must_not_silently_lose_first_pan() {
        let ctx = egui::Context::default();
        let mut s = Studio::with_context(&ctx);
        s.quality = 0.25;
        let frame = |s: &mut Studio, events| {
            headless(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024., 720.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| s.draw(ui),
            );
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let a = egui::pos2(607., 330.);
        let b = a + egui::vec2(38., 19.);
        let c = b + egui::vec2(38., 19.);
        frame(&mut s, vec![egui::Event::PointerMoved(a)]);
        let origin = s.view.re.clone();
        frame(&mut s, vec![button(a, true)]);
        frame(&mut s, vec![egui::Event::PointerMoved(b)]);
        frame(&mut s, vec![button(b, false)]);
        frame(&mut s, vec![]);
        let first = s.view.re.clone();
        assert_ne!(origin, first);
        assert!(s.history.can_undo());
        frame(&mut s, vec![button(b, true)]);
        frame(&mut s, vec![egui::Event::PointerMoved(c)]);
        assert_ne!(first, s.view.re);
        let m = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        frame(
            &mut s,
            vec![
                egui::Event::ModifiersChanged(m),
                egui::Event::Key {
                    key: egui::Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: m,
                },
            ],
        );
        frame(&mut s, vec![button(c, false)]);
        assert_ne!(
            s.view.re, origin,
            "Ctrl+Z while dragging silently discarded the previously completed pan"
        );
        if s.view.re != first {
            s.restore_edit(true);
        }
        assert_eq!(s.view.re, first);
    }
}

#[cfg(test)]
mod preview5_render {
    use super::*;

    fn wait_geometry(s: &mut Studio) {
        let end = Instant::now() + Duration::from_secs(5);
        while s.rendering {
            assert!(Instant::now() < end);
            s.receive();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn first_pan(ctx: &egui::Context) -> Studio {
        let mut s = Studio::with_context(ctx);
        s.appearance.fast_motion = true;
        s.appearance.adaptive = true;
        s.backend = Backend::Cpu;
        s.pan_drag = Some(PanDrag {
            horizontal: true,
            range: 1.,
            other: 0.,
            latch: None,
        });
        s.set_pan_offsets(0.1, 0.);
        s.schedule(48, 32);
        wait_geometry(&mut s);
        s.update_texture(ctx);
        assert!(s.colour_worker.busy && s.displayed.is_none());
        s
    }

    #[test]
    fn pan_slider_keeps_up_when_geometry_outruns_colours() {
        let ctx = egui::Context::default();
        let mut s = first_pan(&ctx);
        let first = s.generation.load(Ordering::Relaxed);
        s.set_pan_offsets(0.2, 0.);
        s.schedule(48, 32);
        wait_geometry(&mut s);
        let end = Instant::now() + Duration::from_secs(5);
        while s.needs_colour {
            assert!(Instant::now() < end);
            s.update_texture(&ctx);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            s.displayed.as_ref().map(|f| f.generation),
            Some(first),
            "First completed moving frame discarded even though the next frame is still colouring"
        );
    }

    #[test]
    fn after_pan_release_do_not_publish_old_moving_frame() {
        let ctx = egui::Context::default();
        let mut s = first_pan(&ctx);
        s.set_pan_offsets(0.3, 0.);
        s.pan_drag = None;
        s.schedule(96, 64);
        assert!(!s.preview_moving());
        let end = Instant::now() + Duration::from_secs(5);
        while s.colour_worker.busy {
            assert!(Instant::now() < end);
            s.update_texture(&ctx);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            s.displayed.is_none(),
            "A previous camera position was newly displayed after slider release"
        );
    }

    #[test]
    fn adaptive_timing_survives_overlapping_geometry_and_colour() {
        let ctx = egui::Context::default();
        let mut s = first_pan(&ctx);
        s.set_pan_offsets(0.2, 0.);
        s.schedule(48, 32);
        let end = Instant::now() + Duration::from_secs(5);
        while s.colour_worker.busy {
            assert!(Instant::now() < end);
            s.update_texture(&ctx);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(s.displayed.is_some());
        assert!(
            s.performance.latency_ms > 0.,
            "The next geometry request erased the timing record for the currently displayed frame"
        );
    }
}

#[cfg(test)]
mod pan_and_precision {
    use super::*;
    #[test]
    fn pan_grid() {
        let mut s = Studio::with_context(&egui::Context::default());
        let mut n = 0;
        for z in [0., 9., 186., 200.] {
            for angle in [-180., -91., -45., 0., 75., 179.] {
                for tilt in [-65., 0., 65.] {
                    for zoom in [0.5, 1., 3.] {
                        s.view.zoom = z;
                        s.reset_pan_sliders();
                        s.colours.camera.axes[..3].copy_from_slice(&[angle, tilt, zoom]);
                        let origin = s.view.clone();
                        s.pan_by(-0.17, 0.29);
                        let [x, y] = s.pan_offsets();
                        assert!(
                            (x + 0.17).abs() < 1e-11 && (y - 0.29).abs() < 1e-11,
                            "{z}, {angle}, {tilt}, {zoom}, {x} {y}"
                        );
                        s.set_pan_offsets(0.0, y);
                        let [x, y] = s.pan_offsets();
                        assert!(x.abs() < 1e-11 && (y - 0.29).abs() < 1e-11);
                        let q = s.video_request(None);
                        assert_eq!(q.start.re, s.view.re);
                        assert_eq!(q.start.im, s.view.im);
                        s.set_pan_offsets(0., 0.);
                        assert_eq!(s.view.re, origin.re);
                        assert_eq!(s.view.im, origin.im);
                        n += 1;
                    }
                }
            }
        }
        eprintln!("Grid {n} passed");
    }
    #[test]
    fn boundary_constant_uses_cpu_fallback() {
        let mut settings = crate::formula::QUADRATIC.settings();
        settings.seed = "0".into();
        settings.recurrence = "1.50000001".into();
        settings.escape_radius = 1.5;
        let p = settings.compile().unwrap();
        let q = RenderRequest {
            camera_aspect: None,
            generation: 1,
            view: View::default(),
            formula: Some(settings.snapshot(&p)),
            width: 101,
            height: 101,
            max_iterations: 8,
            samples: 1,
        };
        let count = |backend| {
            let f = fractal::render_on(backend, &q, &AtomicU64::new(1), false).unwrap();
            eprintln!("{}", f.renderer);
            f.values.iter().filter(|v| **v < 0.).count()
        };
        assert_eq!(count(Backend::Cpu), count(Backend::Gpu));
    }
}

#[test]
fn sharp_tiles_require_the_requested_camera_and_lens() {
    let mut s = Studio::with_context(&egui::Context::default());
    s.navigation.requested = Some(s.view.clone().with_camera(&s.colours.camera));
    assert!(s.tiles_match_view());
    s.pan_by(0.1, -0.2);
    assert!(!s.tiles_match_view());
    s.set_pan_offsets(0., 0.);
    assert!(s.tiles_match_view());
    s.colours.camera.axes[0] = 24.;
    assert!(!s.tiles_match_view());
}

#[test]
fn invalid_formula_stops_existing_playback_and_disables_play() {
    let ctx = egui::Context::default();
    let mut s = Studio::with_context(&ctx);
    s.timeline.play_from_start(&s.video_options);
    assert!(s.timeline.is_moving());
    let mut settings = crate::formula::JULIA.settings();
    settings.seed = "(".into();
    s.formula.load(Some(settings));
    headless(&ctx, Default::default(), |ui| s.draw(ui));
    assert!(!s.timeline.is_moving());
    assert!(s.timeline.play_blocked);
    s.formula.enabled = false;
    headless(&ctx, Default::default(), |ui| s.draw(ui));
    assert!(!s.timeline.play_blocked);
}

#[cfg(test)]
mod test_gesture;

#[cfg(test)]
mod test_history;

#[cfg(test)]
mod test_precision;

#[cfg(test)]
mod test_renderer;

#[cfg(test)]
mod test_root;

#[cfg(test)]
include!("regression/audit_files.rs");

#[cfg(test)]
include!("regression/audit_fp.rs");

#[cfg(test)]
include!("regression/audit_full.rs");

#[cfg(test)]
include!("regression/audit_pointer.rs");

#[cfg(test)]
include!("regression/audit_pointer2.rs");

#[cfg(test)]
include!("regression/audit_render.rs");
