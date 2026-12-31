use super::super::options::Panel;
use super::super::{OmacusApp, SheetAction};
use super::{Event, ImeEvent, Key, Modifiers as Mods, press, release, vec2};
use Key::*;
use eframe::{App, CreationContext, Frame, egui};
use std::{env, fs, process::Command};

fn run_in_profile(test: impl FnOnce(&mut OmacusApp)) {
    if env::var_os("OMACUS_TEST_PROFILE").is_none() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir_all(root.join(".cache/omacus")).unwrap();
        fs::write(
            root.join(".cache/omacus/rates.json"),
            r#"{"fetched_at":18446744073709551615,"rates":{}}"#,
        )
        .unwrap();
        fs::create_dir(root.join("pages")).unwrap();
        fs::write(root.join("pages/park.txt"), "# Park\n6").unwrap();
        fs::write(root.join("pages/cafe.txt"), "# Café\n3 + 5").unwrap();
        fs::write(
            root.join("state.json"),
            r#"{"seeded":true,"order":["park","cafe"],"active":"park","cursors":{"park":8,"cafe":8}}"#,
        )
        .unwrap();
        let output = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env_clear()
            .env("HOME", root)
            .env("OMACUS_DATA_DIR", root)
            .env("OMACUS_NO_UPDATE_CHECK", "1")
            .env("OMACUS_TEST_PROFILE", root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let profile = env::var_os("OMACUS_TEST_PROFILE").unwrap();
    assert_eq!(env::var_os("HOME").unwrap(), profile);
    assert_eq!(env::var_os("OMACUS_DATA_DIR").unwrap(), profile);
    let cc = CreationContext::_new_kittest(egui::Context::default());
    let mut app = OmacusApp::new(&cc, Default::default());
    frame(&mut app, []);
    test(&mut app);
}

fn paint(app: &mut OmacusApp, events: impl Into<Vec<Event>>) -> egui::FullOutput {
    let mut input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            vec2(980.0, 600.0),
        )),
        events: events.into(),
        ..Default::default()
    };
    let ctx = app.ctx.clone();
    app.raw_input_hook(&ctx, &mut input);
    let mut output = ctx.run_ui(input, |ui| app.ui(ui, &mut Frame::_new_kittest()));
    output.textures_delta.clear();
    output
}

fn frame(app: &mut OmacusApp, events: impl Into<Vec<Event>>) {
    paint(app, events);
}

#[test]
fn escape_after_switching_settings_sections_dismisses_sync() {
    run_in_profile(|app| {
        app.open_sync_tab();
        frame(app, []);
        assert_ne!(app.sync.screen, crate::sync::Screen::Closed);
        app.help = Some(crate::help::Tab::Privacy);
        frame(app, []);
        frame(app, [press(Escape, Mods::NONE, false), release(Escape)]);
        frame(app, []);
        assert_eq!(app.sync.screen, crate::sync::Screen::Closed);
        assert_eq!(app.help, None);
        assert_eq!(app.store.current().id, "park");
    });
}

#[test]
fn shortcut_search_keeps_the_page_and_insertion_point() {
    run_in_profile(|app| {
        frame(
            app,
            [press(ArrowLeft, Mods::NONE, false), release(ArrowLeft)],
        );
        frame(app, [press(F1, Mods::NONE, false), release(F1)]);
        frame(app, []);
        frame(
            app,
            [press(F, Mods::CTRL | Mods::COMMAND, false), release(F)],
        );
        assert!(!app.page_find.open);
        let output = paint(app, [Event::Text("ShIFt".into())]);
        let visible = |label: &str| {
            output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(t)
                    if t.galley.text() == label && shape.clip_rect.contains(t.pos))
            })
        };
        assert!(visible("Ctrl+Shift+C"));
        assert!(visible("Copy the last result"));
        assert!(!visible("Ctrl+N"));
        assert_eq!(app.store.current().text, "# Park\n6");
        frame(app, [press(Escape, Mods::NONE, false), release(Escape)]);
        frame(app, []);
        frame(app, [Event::Text("4".into())]);
        assert_eq!(app.store.current().id, "park");
        assert_eq!(app.store.current().text, "# Park\n46");
    });
}

fn sidebar_label(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
    output
        .shapes
        .iter()
        .find_map(|shape| {
            if let egui::Shape::Text(text) = &shape.shape
                && text.galley.text() == label
                && text.pos.x < 200.0
                && shape.clip_rect.contains(text.pos)
            {
                return Some(text.pos);
            }
            None
        })
        .unwrap_or_else(|| panic!("missing sidebar row {label}"))
}

fn incoming(app: &mut OmacusApp, ids: &[String]) {
    let sidebar: Vec<_> = ids
        .iter()
        .map(|id| serde_json::json!({"type":"page","id":id}))
        .collect();
    let shell = app.sync.display_shell(&crate::sync::Work::Poll);
    let mut worker = std::mem::replace(&mut app.sync, shell);
    worker.testing_present(serde_json::json!({"sidebar":sidebar}).to_string());
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(worker).unwrap();
    app.sync_job = Some(rx);
}

fn wheel(points: f32) -> [Event; 2] {
    [
        Event::PointerMoved(egui::pos2(90.0, 300.0)),
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, points),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Mods::NONE,
        },
    ]
}

#[test]
fn incoming_rows_keep_the_scrolled_sidebar_steady_on_the_first_frame() {
    run_in_profile(|app| {
        let pages = std::path::PathBuf::from(env::var_os("HOME").unwrap()).join("pages");
        let mut ids = vec![];
        for i in 0..36 {
            let id = format!("ledger{i}");
            fs::write(pages.join(format!("{id}.txt")), format!("# Ledger {i}\n3")).unwrap();
            ids.push(id);
        }
        ids.extend(["park".into(), "cafe".into()]);
        incoming(app, &ids);
        let first = paint(app, []);
        sidebar_label(&first, "Ledger 0");
        frame(app, wheel(-252.0));
        for _ in 0..30 {
            frame(app, []);
        }
        let before = sidebar_label(&paint(app, []), "Ledger 14");
        fs::write(pages.join("new.txt"), "# New\n9").unwrap();
        ids.insert(0, "new".into());
        incoming(app, &ids);
        assert_eq!(sidebar_label(&paint(app, []), "Ledger 14"), before);
        assert_eq!(app.store.sheets[0].id, "new");
        let last = ids.pop().unwrap();
        ids.insert(0, last);
        incoming(app, &ids);
        assert_eq!(sidebar_label(&paint(app, []), "Ledger 14"), before);
        assert_eq!(app.store.sheets[0].id, "cafe");
        assert_eq!(app.store.current().id, "park");
        assert_eq!(app.store.current().cursor, 8);
        frame(app, wheel(84.0));
        assert!(sidebar_label(&paint(app, []), "Ledger 14").y > before.y);
    });
}

#[test]
fn incoming_reorder_does_not_redirect_a_sidebar_click() {
    run_in_profile(|app| {
        let pos = sidebar_label(&paint(app, []), "Café") + vec2(6.0, 6.0);
        let button = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Mods::NONE,
        };
        frame(app, [Event::PointerMoved(pos), button(true)]);
        fs::write(
            std::path::PathBuf::from(env::var_os("HOME").unwrap()).join("pages/new.txt"),
            "# New\n9",
        )
        .unwrap();
        incoming(app, &["cafe".into(), "new".into(), "park".into()]);
        let changed = paint(app, []);
        assert!(sidebar_label(&changed, "Café").y < pos.y - 10.0);
        frame(app, [button(false)]);
        assert_ne!(app.store.current().id, "new");
    });
}

fn command(key: Key) -> Event {
    press(key, Mods::CTRL | Mods::COMMAND, false)
}

fn text(value: &str) -> Event {
    Event::Text(value.into())
}

mod reviews;

fn switch_and_type(app: &mut OmacusApp, key: Event, up: Event) {
    frame(
        app,
        [
            key,
            up,
            press(Num7, Mods::NONE, false),
            text("7"),
            release(Num7),
        ],
    );
    assert_eq!(app.store.active, 1);
    assert_eq!(app.store.sheets[1].text, "# Café\n37 + 5");
    assert!(app.ctx.memory(|m| m.has_focus(app.editor_id.unwrap())));
    frame(app, [text("8")]);
    assert_eq!(app.store.sheets[0].text, "# Park\n6");
    assert_eq!(app.store.sheets[1].text, "# Café\n378 + 5");
    assert_eq!(app.store.sheets[1].cursor, 10);
}

#[test]
fn number_shortcut_and_typing_in_one_frame() {
    run_in_profile(|app| {
        switch_and_type(app, command(Num2), release(Num2));
    });
}

#[test]
fn switcher_confirmation_and_typing_in_one_frame() {
    run_in_profile(|app| {
        frame(app, [command(J), release(J)]);
        frame(app, [text("caf")]);
        switch_and_type(app, press(Enter, Mods::NONE, false), release(Enter));
    });
}

#[test]
fn each_keystroke_stays_on_its_side_of_the_shortcut() {
    run_in_profile(|app| {
        for _ in 0..4 {
            frame(app, [text("4"), command(Num2), release(Num2), text("7")]);
            frame(app, [text("8"), command(Num1), release(Num1)]);
        }
        assert_eq!(app.store.sheets[0].text, "# Park\n64444");
        assert_eq!(app.store.sheets[1].text, "# Café\n378787878 + 5");
    });
}

#[test]
fn a_quit_in_the_same_batch_saves_the_new_page() {
    run_in_profile(|app| {
        frame(app, [command(Num2), release(Num2), text("78"), command(Q)]);
        let saved = crate::sheets::Store::open_library();
        assert_eq!(saved.active, 1);
        assert_eq!(saved.sheets[0].text, "# Park\n6");
        assert_eq!(saved.sheets[1].text, "# Café\n378 + 5");
        assert_eq!(saved.sheets[1].cursor, 10);
    });
}

#[test]
fn find_cannot_take_input_after_page_navigation() {
    run_in_profile(|app| {
        frame(app, [command(F), release(F)]);
        frame(
            app,
            [command(Num2), release(Num2), Event::Paste("7\n8".into())],
        );
        assert_eq!(app.page_find.query, "");
        assert_eq!(app.store.sheets[1].text, "# Café\n37\n8 + 5");
        app.ctx
            .memory_mut(|m| m.request_focus(egui::Id::unique("side-page-search")));
        frame(app, [command(Num1), release(Num1), text("2")]);
        assert_eq!(app.side_query, "");
        assert_eq!(app.store.sheets[0].text, "# Park\n62");
    });
}

#[test]
fn switcher_query_and_editor_keep_their_own_composed_input() {
    run_in_profile(|app| {
        frame(
            app,
            [
                command(J),
                release(J),
                Event::Ime(ImeEvent::Commit("Caf".into())),
                press(Enter, Mods::NONE, false),
                release(Enter),
                text("é"),
                Event::Paste("7\n8".into()),
            ],
        );
        assert_eq!(app.store.sheets[0].text, "# Park\n6");
        assert_eq!(app.store.sheets[1].text, "# Café\n3é7\n8 + 5");
        frame(
            app,
            [
                command(Num1),
                release(Num1),
                Event::Ime(ImeEvent::Preedit {
                    text: "a".into(),
                    active_range_chars: None,
                }),
                Event::Ime(ImeEvent::Commit("あ".into())),
            ],
        );
        assert_eq!(app.store.sheets[0].text, "# Park\n6あ");
    });
}

#[test]
fn failed_switcher_confirmation_does_not_edit_the_page() {
    run_in_profile(|app| {
        frame(app, [command(J), release(J), text("no match")]);
        frame(
            app,
            [press(Enter, Mods::NONE, false), release(Enter), text("7")],
        );
        assert!(app.switcher.is_some());
        assert_eq!(app.store.sheets[0].text, "# Park\n6");
        assert_eq!(app.store.sheets[1].text, "# Café\n3 + 5");
    });
}

fn open_park_dialog(app: &mut OmacusApp, action: SheetAction) {
    app.apply(SheetAction::Select(1));
    assert_eq!(app.store.current().id, "cafe");
    assert_eq!(app.store.sheets[0].id, "park");
    app.apply(action);
    frame(app, []);
    if app.handle_edit.is_some() {
        frame(app, [text("garden")]);
    }
}

fn confirm_dialog(app: &mut OmacusApp) {
    frame(app, [press(Enter, Mods::NONE, false), release(Enter)]);
}

const REORDER: &str = r#"{"sidebar":[{"type":"page","id":"cafe"},{"type":"page","id":"park"}]}"#;
const TRASH_PARK: &str = r#"{"trash":[{"id":"park"}]}"#;

#[test]
fn pointer_press_and_release_on_another_rows_dots_keep_the_editor_selection() {
    run_in_profile(|app| {
        frame(app, [command(A), release(A)]);
        let editor = app.editor_id.unwrap();
        let selection = |app: &OmacusApp| {
            egui::TextEdit::load_state(&app.ctx, editor)
                .unwrap()
                .cursor
                .char_range()
                .unwrap()
        };
        let before = selection(app);
        assert!(!before.is_empty());
        let pos = egui::pos2(
            app.store.sidebar_width - 25.0,
            sidebar_label(&paint(app, []), "Café").y + 6.0,
        );
        let click = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Mods::NONE,
        };
        frame(app, [Event::PointerMoved(pos), click(true)]);
        frame(app, []);
        frame(app, [click(false)]);
        frame(app, []);
        assert!(egui::Popup::is_any_open(&app.ctx));
        assert_eq!(selection(app), before);
        frame(
            app,
            [press(ArrowDown, Mods::NONE, false), release(ArrowDown)],
        );
        frame(app, []);
        confirm_dialog(app);
        frame(app, []);
        assert!(app.options.is_some());
        frame(app, [press(Escape, Mods::NONE, false), release(Escape)]);
        frame(app, []);
        frame(app, []);
        assert!(app.options.is_none());
        assert_eq!(selection(app), before);
    });
}

#[test]
fn rename_page_tracks_a_nonactive_twin_without_touching_selection() {
    run_in_profile(|app| {
        app.store.sheets[0].text = "# Café\nseats = 18\nseats * 24".into();
        let handle = app.store.sheets[0].handle.clone();
        app.apply(SheetAction::Select(1));
        frame(app, []);
        frame(app, [text(" draft")]);
        frame(app, [press(A, Mods::COMMAND, false), release(A)]);
        let editor = app.editor_id.unwrap();
        let selection = |app: &OmacusApp| {
            egui::TextEdit::load_state(&app.ctx, editor)
                .unwrap()
                .cursor
                .char_range()
                .unwrap()
        };
        let selected = selection(app);
        assert_ne!(selected.primary.index, selected.secondary.index);
        let draft = app.store.current().text.clone();
        app.apply(SheetAction::Options(Panel::RenamePage, "park".into()));
        frame(app, []);
        frame(app, [text("Harbor")]);
        app.store.apply_shared(REORDER);
        confirm_dialog(app);
        frame(app, []);
        assert!(app.options.is_none());
        assert_eq!(app.store.current().id, "cafe");
        assert_eq!(app.store.current().text, draft);
        assert_eq!(selection(app), selected);
        assert!(app.ctx.memory(|m| m.has_focus(editor)));
        assert_eq!(app.store.sheets[1].text, "# Harbor\nseats = 18\nseats * 24");
        assert_eq!(app.store.sheets[1].handle, handle);
    });
}

#[test]
fn page_names_never_overwrite_math_comments_or_a_changed_first_line() {
    run_in_profile(|app| {
        for line in [
            "18 * 24",
            "seats = 18",
            "# 18 * 24",
            "# cost = 95",
            "# @other.price",
            "// Note",
            "Note",
            "#123456",
        ] {
            let text_before = format!("\r\n{line}\r\nseat = 4\r\n");
            app.store.sheets[0].text = text_before.clone();
            app.apply(SheetAction::Options(Panel::RenamePage, "park".into()));
            frame(app, []);
            frame(app, [text("A title")]);
            confirm_dialog(app);
            assert_eq!(
                app.store.sheets[0].text,
                format!("# A title\r\n{text_before}")
            );
        }
        app.apply(SheetAction::Options(Panel::RenamePage, "park".into()));
        frame(app, []);
        frame(app, [text("Mine")]);
        app.store.sheets[0].text = "# New from sync\n5".into();
        confirm_dialog(app);
        assert!(app.options.is_some());
        assert_eq!(app.store.sheets[0].text, "# New from sync\n5");
        app.store.apply_shared(TRASH_PARK);
        confirm_dialog(app);
        assert!(app.options.is_none());
        assert_eq!(app.store.current().id, "cafe");
    });
}

#[test]
fn new_folder_waits_for_confirmation_and_does_not_steal_page_shortcuts() {
    run_in_profile(|app| {
        app.apply(SheetAction::NewFolderAt(None));
        frame(app, []);
        frame(app, [text("Quotes")]);
        frame(app, [press(N, Mods::COMMAND, false), release(N)]);
        frame(app, [press(Escape, Mods::NONE, false), release(Escape)]);
        assert!(app.options.is_none());
        assert!(app.store.folders().is_empty());
        assert_eq!(app.store.sheets.len(), 2);
        assert_eq!(app.store.current().text, "# Park\n6");
        app.apply(SheetAction::NewFolderAt(None));
        frame(app, []);
        confirm_dialog(app);
        assert!(app.options.is_some());
        assert!(app.store.folders().is_empty());
        frame(app, []);
        frame(app, [text("Quotes")]);
        confirm_dialog(app);
        let folder = &app.store.folders()[0];
        assert_eq!(folder.name, "Quotes");
        app.apply(SheetAction::Options(Panel::NewPage, folder.id.clone()));
        frame(app, []);
        frame(app, [text("Venue")]);
        confirm_dialog(app);
        frame(app, []);
        frame(app, [text("18 * 24")]);
        assert_eq!(app.store.current().text, "# Venue\n18 * 24");
        assert_eq!(
            app.store
                .folder_of(&app.store.sheets[app.store.active].id)
                .as_ref(),
            Some(&folder.id)
        );
    });
}

#[test]
fn delete_dialog_follows_the_page_after_sync() {
    run_in_profile(|app| {
        open_park_dialog(app, SheetAction::Delete(0));
        app.store.apply_shared(REORDER);
        assert_eq!(app.store.sheets[0].id, "cafe");
        confirm_dialog(app);
        assert_eq!(app.store.sheets.len(), 1);
        assert_eq!(app.store.sheets[0].id, "cafe");
    });
}

#[test]
fn handle_dialog_follows_the_page_after_sync() {
    run_in_profile(|app| {
        open_park_dialog(app, SheetAction::Handle(0));
        let cafe = app.store.current().handle.clone();
        app.store.apply_shared(REORDER);
        assert_eq!(app.store.sheets[0].id, "cafe");
        confirm_dialog(app);
        assert_eq!(app.store.sheets[0].handle, cafe);
        assert_eq!(app.store.sheets[1].handle, "garden");
    });
}

#[test]
fn delete_dialog_ignores_confirmation_if_sync_removed_the_page() {
    run_in_profile(|app| {
        open_park_dialog(app, SheetAction::Delete(0));
        app.store.apply_shared(TRASH_PARK);
        assert_eq!(app.store.sheets[0].id, "cafe");
        confirm_dialog(app);
        assert!(app.pending_delete.is_none());
        assert_eq!(app.store.sheets[0].id, "cafe");
    });
}

#[test]
fn handle_dialog_ignores_confirmation_if_sync_removed_the_page() {
    run_in_profile(|app| {
        open_park_dialog(app, SheetAction::Handle(0));
        let cafe = app.store.current().handle.clone();
        app.store.apply_shared(TRASH_PARK);
        assert_eq!(app.store.sheets[0].id, "cafe");
        confirm_dialog(app);
        assert_eq!(app.store.sheets[0].handle, cafe);
        assert!(app.handle_edit.is_none());
        assert!(!app.handle_commit);
    });
}

#[test]
fn delete_dialog_closes_when_sync_removes_the_page_before_confirmation() {
    run_in_profile(|app| {
        open_park_dialog(app, SheetAction::Delete(0));
        app.store.apply_shared(TRASH_PARK);
        frame(app, []);
        assert!(app.pending_delete.is_none());
        assert_eq!(app.store.current().id, "cafe");
    });
}

#[test]
fn page_dialogs_still_confirm_without_sync() {
    run_in_profile(|app| {
        open_park_dialog(app, SheetAction::Handle(0));
        confirm_dialog(app);
        assert_eq!(app.store.sheets[0].handle, "garden");
        open_park_dialog(app, SheetAction::Delete(0));
        confirm_dialog(app);
        assert_eq!(app.store.sheets.len(), 1);
        assert_eq!(app.store.sheets[0].id, "cafe");
    });
}
