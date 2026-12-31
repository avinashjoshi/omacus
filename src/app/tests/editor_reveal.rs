use super::super::{OmacusApp, editor_fonts};
use super::{Event, Key, Modifiers, press, release};
use crate::update::{State, Updates};
use eframe::egui::{self, Pos2, Rect, text::CCursor, vec2};
use eframe::{App, CreationContext, Frame};
use std::{env, fs, process::Command};

fn with_page(text: &str, cursor: usize, check: impl FnOnce(&mut OmacusApp)) {
    if env::var_os("OMACUS_REVEAL_TEST").is_none() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        fs::create_dir_all(home.join("pages")).unwrap();
        fs::write(home.join("pages/trip.txt"), text).unwrap();
        fs::write(home.join("pages/park.txt"), "# Park\n6").unwrap();
        let state = serde_json::json!({
            "active": "trip",
            "order": ["trip", "park"],
            "cursors": {"trip": cursor, "park": 8},
            "seeded": true
        });
        fs::write(home.join("state.json"), state.to_string()).unwrap();
        fs::create_dir_all(home.join(".cache/omacus")).unwrap();
        fs::write(
            home.join(".cache/omacus/rates.json"),
            r#"{"fetched_at":18446744073709551615,"rates":{"USD":1}}"#,
        )
        .unwrap();
        let result = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env_clear()
            .env("HOME", home)
            .env("OMACUS_DATA_DIR", home)
            .env("OMACUS_NO_UPDATE_CHECK", "1")
            .env("OMACUS_SYNC_URL", "http://127.0.0.1:1")
            .env("OMACUS_REVEAL_TEST", home)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    let home = env::var_os("OMACUS_REVEAL_TEST").unwrap();
    assert_eq!(env::var_os("HOME").unwrap(), home);
    assert_eq!(env::var_os("OMACUS_DATA_DIR").unwrap(), home);
    let cc = CreationContext::_new_kittest(egui::Context::default());
    let mut app = OmacusApp::new(&cc, editor_fonts());
    assert_eq!(app.store.current().text, text);
    assert_eq!(app.store.current().cursor, cursor);
    check(&mut app);
}

fn paint(app: &mut OmacusApp, events: impl Into<Vec<Event>>, size: egui::Vec2) -> egui::FullOutput {
    let mut input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        events: events.into(),
        ..Default::default()
    };
    app.raw_input_hook(&app.ctx.clone(), &mut input);
    let mut output = app
        .ctx
        .clone()
        .run_ui(input, |ui| app.ui(ui, &mut Frame::_new_kittest()));
    output.textures_delta.clear();
    output
}

fn frame(app: &mut OmacusApp, events: impl Into<Vec<Event>>, at: usize) -> (Rect, Rect) {
    let output = paint(app, events, vec2(680.0, 360.0));
    editor_row(&output, &app.store.current().text, at)
}

fn editor_row(output: &egui::FullOutput, page: &str, at: usize) -> (Rect, Rect) {
    output
        .shapes
        .iter()
        .find_map(|shape| {
            if let egui::Shape::Text(text) = &shape.shape
                && text.galley.text() == page
            {
                let row = text
                    .galley
                    .pos_from_cursor(CCursor::new(at))
                    .translate(text.pos.to_vec2());
                return Some((shape.clip_rect, row));
            }
            None
        })
        .expect("editor was painted")
}

fn text_rect(output: &egui::FullOutput, text: &str) -> Rect {
    output
        .shapes
        .iter()
        .find_map(|s| {
            if let egui::Shape::Text(t) = &s.shape
                && t.galley.text() == text
            {
                let rect = t.galley.rect.translate(t.pos.to_vec2());
                assert!(
                    s.clip_rect.contains_rect(rect),
                    "{text}: {rect:?} outside {:?}",
                    s.clip_rect
                );
                return Some(rect);
            }
            None
        })
        .unwrap_or_else(|| panic!("missing {text}"))
}

#[test]
fn update_arrival_preserves_the_scrolled_editor_and_later_keeps_the_shortcut() {
    let page = format!("# Ferry\n{}6 * 7", "5 + 3\n".repeat(28));
    with_page(&page, page.len(), |app| {
        app.results = app.engine.eval_document(&page);
        app.results_exact = true;
        let size = vec2(980.0, 360.0);
        paint(app, [], size);
        let before = paint(app, [], size);
        let focus = app.ctx.memory(|m| m.focused()).unwrap();
        app.updates = Updates::fixture(State::Available);
        let after = paint(app, [], size);
        assert_eq!(app.ctx.memory(|m| m.focused()), Some(focus));
        assert_eq!(
            editor_row(&before, &page, page.len()),
            editor_row(&after, &page, page.len())
        );
        for label in ["Ferry", "42"] {
            assert_eq!(text_rect(&before, label), text_rect(&after, label));
        }
        assert!(app.help.is_none());
        let click = |app: &mut OmacusApp, pos| {
            let event = |pressed| Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: Modifiers::NONE,
            };
            paint(app, [Event::PointerMoved(pos), event(true)], size);
            paint(app, [event(false)], size);
            paint(app, [], size)
        };
        let shortcut = text_rect(&after, "Update").center();
        let panel = click(app, shortcut);
        assert_eq!(app.help, Some(crate::help::Tab::Updates));
        assert_eq!(app.updates.available().unwrap().state, State::Available);
        let notebook = click(app, text_rect(&panel, "Later").center());
        assert!(app.help.is_none());
        assert_eq!(shortcut, text_rect(&notebook, "Update").center());
        paint(app, [Event::Text("3".into())], size);
        assert_eq!(app.store.current().text, format!("{page}3"));
    });
}

#[test]
fn updates_shortcut_starts_at_the_actions_after_scrolling_a_short_window() {
    with_page("1", 1, |app| {
        let size = vec2(420.0, 220.0);
        app.updates = Updates::fixture(State::Installed {
            restart_error: None,
        });
        app.open_updates();
        paint(app, [], size);
        let first = text_rect(&paint(app, [], size), "Save and restart");
        paint(
            app,
            [
                Event::PointerMoved(egui::pos2(180.0, 150.0)),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -550.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: Modifiers::NONE,
                },
            ],
            size,
        );
        for _ in 0..30 {
            paint(app, [], size);
        }
        text_rect(&paint(app, [], size), "Check for updates automatically");
        app.dismiss_sync_window();
        paint(app, [], size);
        app.open_updates();
        paint(app, [], size);
        assert_eq!(first, text_rect(&paint(app, [], size), "Save and restart"));
    });
}

#[test]
fn update_restart_retries_failed_writes_and_launches_only_after_the_latest_edit() {
    with_page("31", 2, |app| {
        let ctx = app.ctx.clone();
        app.updates = Updates::fixture(State::Installed {
            restart_error: None,
        });
        app.open_updates();
        let path = app.store.directory().unwrap().join("trip.txt");
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        app.store.current().text.push('2');
        app.store.current().mark_dirty();
        app.save();
        app.restart(&ctx, || panic!("must not launch on failed save"));
        assert!(!app.quit_without_saving && app.help.is_none());
        assert_eq!(
            app.toast.as_ref().unwrap().text,
            "Couldn’t finish saving. Retry in Updates."
        );
        assert_eq!(app.store.current().text, "312");
        assert!(app.store.has_unsaved());
        fs::remove_dir(&path).unwrap();
        app.restart(&ctx, || Err(std::io::Error::other("missing app")));
        assert!(!app.quit_without_saving);
        assert!(
            matches!(app.updates.available().unwrap().state, State::Installed { restart_error: Some(e) } if e.contains("missing app"))
        );
        app.store.current().text.push('4');
        app.store.current().mark_dirty();
        app.restart(&ctx, || {
            assert_eq!(fs::read_to_string(path).unwrap(), "3124");
            Ok(())
        });
        assert!(app.quit_without_saving);
    });
}

#[test]
fn override_beats_the_app_default_at_restore_and_when_painting_answers() {
    let note = format!(
        "{}9 * 8",
        "4 + 8 + 9 + 17 + 250 + 156 + 770 + 470 + 820 + 710 + 960 + 140 + 610 + 103 + 104\n"
            .repeat(24)
    );
    let end = note.chars().count();
    with_page(&note, end, |app| {
        for inline in [true, false] {
            app.settings.hide_answers = !inline;
            app.store.views.inline.insert("trip".to_string(), inline);
            app.restored.clear();
            app.results = app.engine.eval_document(&note);
            let output = paint(app, [], vec2(1600.0, 600.0));
            let (clip, row) = editor_row(&output, &note, end);
            assert!(clip.contains_rect(row));
            let answer = text_rect(&output, "72");
            if inline {
                assert!(answer.left() < row.left() + 50.0);
            } else {
                assert!(answer.left() > row.left() + 500.0);
            }
        }
    });
}

#[test]
fn wide_answers_hold_their_edge_and_status_never_moves_the_note() {
    let text = "# Packing\n9 * 8\n6 * 7";
    with_page(text, 0, |app| {
        app.results = app.engine.eval_document(text);
        let wide = vec2(1600.0, 600.0);
        let before = paint(app, [], wide);
        let page = text_rect(&before, text);
        assert_eq!(text_rect(&before, "72").right(), page.left() + 832.0);
        assert_eq!(text_rect(&before, "42").right(), page.left() + 832.0);
        app.sync.preview("waiting");
        let after = paint(app, [], wide);
        assert!(after.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(t)
                if t.galley.text() == "Device waiting" && t.pos.x > page.right()
                && t.pos.y + t.galley.size().y < page.top())
        }));
        assert_eq!(page, text_rect(&after, text));
        let wider = paint(app, [], vec2(1920.0, 600.0));
        assert_eq!(text_rect(&before, "42"), text_rect(&wider, "42"));
        app.settings.hide_answers = true;
        assert!(text_rect(&paint(app, [], wide), "42").left() < page.right() + 32.0);
    });
}

#[test]
fn shrinking_the_window_keeps_a_visible_caret_on_its_formula() {
    let text = format!(
        "{}45 * 2",
        "8 + 10 + 20 + 30 + 40 + 50 + 60 + 70 + 80 + 90\n".repeat(35)
    );
    with_page(&text, text.len(), |app| {
        app.results = app.engine.eval_document(&text);
        app.results_exact = true;
        for size in [vec2(1600.0, 600.0), vec2(420.0, 220.0), vec2(980.0, 600.0)] {
            let output = paint(app, [], size);
            let (clip, row) = editor_row(&output, &text, text.len());
            assert!(clip.contains_rect(row), "{row:?} outside {clip:?}");
            assert!((row.center().y - text_rect(&output, "90").center().y).abs() <= 1.0);
        }
    });
}

#[test]
fn narrow_answers_keep_the_sign_units_and_every_digit_when_copied() {
    let text = "# Quick sums\n$0 - $12345.67\n12345 km to cm\n0 - 2 ^ 200\n6 * 7";
    with_page(text, 0, |app| {
        app.store.set_sidebar_width(292.0);
        app.results = app.engine.eval_document(text);
        app.results_exact = true;
        let number = app.results[3].display.clone();
        let small = vec2(420.0, 600.0);
        for inline in [false, true] {
            app.settings.hide_answers = inline;
            let output = paint(app, [], small);
            let page = text_rect(&output, text);
            assert_eq!(page.left(), 48.0 + 24.0);
            text_rect(&output, "-$12,345.67");
            text_rect(&output, "1,234,500,000 cm");
            let long = text_rect(&output, &number);
            assert!(long.height() > 40.0);
            assert!(output.shapes.iter().any(|s| {
                matches!(&s.shape, egui::Shape::Text(t)
                    if t.galley.text() == number && t.galley.rows[0].text().starts_with("-1,606"))
            }));
            assert!(long.bottom() < text_rect(&output, "42").top());
            for (expected, pos) in [
                ("-$12,345.67", text_rect(&output, "-$12,345.67").center()),
                (number.as_str(), long.center()),
            ] {
                let click = |pressed| Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                };
                paint(app, [Event::PointerMoved(pos), click(true)], small);
                let copied = paint(app, [click(false)], small);
                assert!(copied.platform_output.commands.iter().any(|c| {
                    matches!(c, egui::OutputCommand::CopyText(value) if value == expected)
                }));
            }
        }
        assert!(app.store.sidebar);
        assert_eq!(app.store.sidebar_width, 292.0);
        assert_eq!(
            text_rect(&paint(app, [], vec2(980.0, 600.0)), text).left(),
            292.0 + 24.0
        );
    });
}

#[test]
fn narrow_pages_preserve_the_wide_choice_and_editor_selection() {
    let text = "# Rail\n12345";
    with_page(text, text.len(), |app| {
        let small = vec2(420.0, 220.0);
        let toggle = || [press(Key::B, Modifiers::COMMAND, false), release(Key::B)];
        frame(app, [], text.len());
        paint(
            app,
            [
                press(Key::ArrowLeft, Modifiers::SHIFT, false),
                release(Key::ArrowLeft),
            ],
            small,
        );
        paint(app, toggle(), small);
        assert!(app.side_drawer);
        assert!(app.store.sidebar);
        paint(app, toggle(), small);
        assert!(!app.side_drawer);
        paint(app, [Event::Text("9".into())], small);
        assert_eq!(app.store.current().text, "# Rail\n12349");
        let wide = vec2(980.0, 600.0);
        paint(app, toggle(), wide);
        assert!(!app.store.sidebar);
        paint(app, toggle(), small);
        paint(app, [press(Key::Escape, Modifiers::NONE, false)], small);
        paint(app, [], wide);
        assert!(!app.side_drawer && !app.store.sidebar);
        assert_eq!(app.store.current().id, "trip");
    });
}

#[test]
fn first_visit_shows_the_typed_row_when_a_shortcut_splits_input() {
    let text = format!("# Trip\n{}Rail: 24 * 1", "Café: 4 * 5\n".repeat(80));
    let end = text.chars().count();
    with_page(&text, end, |app| {
        app.store.select(1);
        app.sheet_switched();
        frame(app, [], 8);
        let (clip, row) = frame(
            app,
            [
                Event::Text("4".into()),
                press(Key::Num1, Modifiers::CTRL | Modifiers::COMMAND, false),
                release(Key::Num1),
                Event::Text("2".into()),
            ],
            end + 1,
        );
        assert_eq!(app.store.sheets[1].text, "# Park\n64");
        assert_eq!(app.store.current().text, format!("{text}2"));
        assert_eq!(app.store.current().cursor, end + 1);
        assert!(clip.contains_rect(row), "{row:?} outside {clip:?}");
    });
}

#[test]
fn first_paint_shows_the_saved_cursor_before_typing() {
    let text = format!("# Trip\n{}Rail: 24 * 1", "Café: 4 * 5\n".repeat(80));
    let end = text.chars().count();
    with_page(&text, end, |app| {
        let (clip, row) = frame(app, [], end);
        assert!(clip.contains_rect(row), "{row:?} outside {clip:?}");
        let (_, typed) = frame(app, [Event::Text("2".into())], end + 1);
        assert_eq!(app.store.current().text, format!("{text}2"));
        assert_eq!(typed.y_range(), row.y_range());
    });
}

#[test]
fn find_wrap_reveals_the_selected_match_on_the_navigation_frame() {
    let prefix = format!("Rail\n# {} \n", "Café day trip ".repeat(120));
    let text = format!("{prefix}Rail");
    with_page(&text, 0, |app| {
        frame(app, [], 0);
        frame(
            app,
            [press(Key::F, Modifiers::COMMAND, false), release(Key::F)],
            0,
        );
        frame(app, [Event::Text("rail".into())], 0);
        let (clip, row) = frame(
            app,
            [
                press(Key::Enter, Modifiers::SHIFT, false),
                release(Key::Enter),
            ],
            prefix.chars().count(),
        );
        assert_eq!(app.page_find.index, 1);
        assert!(clip.contains_rect(row), "{row:?} outside {clip:?}");
        let (clip, row) = frame(
            app,
            [
                press(Key::Enter, Modifiers::NONE, false),
                release(Key::Enter),
            ],
            0,
        );
        assert_eq!(app.page_find.index, 0);
        assert!(clip.contains_rect(row), "{row:?} outside {clip:?}");
    });
}

#[test]
fn answer_rows_keep_the_saved_cursor_in_view_until_user_scroll() {
    let text = format!(
        "{}Landing",
        "Rail for the week: 123456 * 654321\n".repeat(80)
    );
    let end = text.chars().count();
    with_page(&text, end, |app| {
        app.calc =
            crate::calc::Calculator::new(omacus_engine::Engine::new(app.rates.table()), || {});
        let (clip, row) = frame(app, [], end);
        assert!(clip.contains_rect(row));
        let answers = app.engine.eval_sheet(&text, &mut Default::default());
        app.results = answers[..40].to_vec();
        let (clip, row) = frame(app, [], end);
        assert!(clip.contains_rect(row), "{row:?} outside {clip:?}");
        frame(
            app,
            [
                Event::PointerMoved(clip.center()),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, 90.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: Modifiers::NONE,
                },
            ],
            end,
        );
        app.results = answers;
        app.results_exact = true;
        let (clip, row) = frame(app, [], end);
        assert!(row.top() > clip.bottom());
    });
}
