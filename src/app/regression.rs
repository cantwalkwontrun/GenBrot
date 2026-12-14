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
    studio.pan_by_slider(1.0, -1.0);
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
                    .show(ui, s.video_timing(), s.formula.parameters());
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
