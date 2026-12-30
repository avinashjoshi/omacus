use super::super::{OmacusApp, editor_fonts};
use super::{Event, Key, Modifiers, press, release};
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

fn frame(app: &mut OmacusApp, events: impl Into<Vec<Event>>, at: usize) -> (Rect, Rect) {
    let mut input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(680.0, 360.0))),
        events: events.into(),
        ..Default::default()
    };
    app.raw_input_hook(&app.ctx.clone(), &mut input);
    let mut output = app
        .ctx
        .clone()
        .run_ui(input, |ui| app.ui(ui, &mut Frame::_new_kittest()));
    output.textures_delta.clear();
    let page = &app.store.current().text;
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
