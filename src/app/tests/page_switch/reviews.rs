use super::*;
use crate::app::TrashPurge;

fn key(key: Key) -> [Event; 2] {
    [press(key, Mods::NONE, false), release(key)]
}

fn click(app: &mut OmacusApp, label: &str) {
    frame(app, []);
    let output = paint(app, []);
    let pos = output
        .shapes
        .iter()
        .find_map(|shape| {
            if let egui::Shape::Text(t) = &shape.shape
                && t.galley.text().lines().next() == Some(label)
            {
                Some(t.pos + vec2(4.0, 5.0))
            } else {
                None
            }
        })
        .unwrap_or_else(|| panic!("Missing {label}"));
    let button = |pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Mods::NONE,
    };
    frame(app, [Event::PointerMoved(pos), button(true)]);
    frame(app, [button(false)]);
}

#[test]
fn matching_excerpt_and_folder_survive_preview_and_escape() {
    run_in_profile(|app| {
        let folder = app.store.create_folder(None).unwrap();
        app.store.rename_folder(&folder, "Workshop");
        app.store.move_item("cafe", Some(&folder), 0);
        app.store.new_sheet_in(None, "# Café\n3 + 12");
        app.store.select(app.store.idx("park").unwrap());
        app.sheet_switched();
        frame(app, [command(J), release(J)]);
        frame(app, [text("3 +")]);
        let hits = app.switcher_hits();
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().any(|hit| hit.detail.contains("Workshop")
            && hit.detail.contains("3 + 5")
            && hit.detail.contains('@')));
        frame(app, key(ArrowDown));
        frame(app, [press(Enter, Mods::SHIFT, false), release(Enter)]);
        assert_eq!(app.store.current().id, "park");
        assert_eq!(app.page_preview.as_ref().unwrap().id, "cafe");
        frame(app, key(Escape));
        assert_eq!(app.switcher.as_ref().unwrap().query, "3 +");
        assert_eq!(app.switcher.as_ref().unwrap().selected, 1);
        frame(app, key(Escape));
        frame(app, [text("8")]);
        assert_eq!(app.store.current().text, "# Park\n68");
    });
}

#[test]
fn a_locked_page_never_supplies_a_search_excerpt_or_output() {
    run_in_profile(|app| {
        app.store.lock_page("cafe", "example").unwrap();
        frame(app, [command(J), release(J)]);
        frame(app, [text("3 + 5")]);
        assert!(app.switcher_hits().is_empty());
        app.store.lock_now();
        frame(app, key(Escape));
        app.apply(SheetAction::Share(1));
        assert!(app.page_preview.is_none());
        app.apply(SheetAction::Preview(1));
        assert!(app.page_preview.is_none());
        assert_eq!(app.store.current().id, "park");
    });
}

#[test]
fn switcher_tracks_the_selected_id_even_below_the_first_nine_rows() {
    run_in_profile(|app| {
        for n in 0..12 {
            app.store.new_sheet_in(None, &format!("# Event {n}\n12"));
        }
        app.store.save().unwrap();
        app.sheet_switched();
        frame(app, [command(J), release(J)]);
        for _ in 0..11 {
            frame(app, key(ArrowDown));
        }
        let output = paint(app, []);
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,egui::Shape::Text(t) if t.galley.text() == "Event 0" && shape.clip_rect.contains(t.pos))));
        app.store.new_sheet_in(None, "# Late arrival");
        frame(app, key(Enter));
        assert_eq!(app.store.current().heading(), "Event 0");
    });
}

#[test]
fn output_belongs_to_the_row_even_when_sync_reorders_the_pages() {
    run_in_profile(|app| {
        app.apply(SheetAction::Preview(1));
        incoming(app, &["cafe".into(), "park".into()]);
        frame(app, []);
        let target = app.page_preview.as_ref().unwrap();
        assert_eq!(target.id, "cafe");
        assert_eq!(target.text, "# Café\n3 + 5");
        assert_eq!(app.store.current().id, "park");
        frame(app, key(Escape));
        let dir = tempfile::tempdir().unwrap();
        app.settings.export_dir = Some(dir.path().into());
        app.store.select(app.store.idx("cafe").unwrap());
        app.sheet_switched();
        let output = app.store.idx("park").unwrap();
        app.store.views.inline.insert("park".into(), true);
        app.store.views.inline.insert("cafe".into(), false);
        app.apply(SheetAction::Share(output));
        assert_eq!(app.page_preview.as_ref().unwrap().id, "park");
        app.page_preview.as_mut().unwrap().results = Some(app.engine.eval_document("# Park\n6"));
        click(app, "Export PDF");
        let file = dir.path().join("Park.pdf");
        let pdf = String::from_utf8_lossy(&fs::read(&file).unwrap()).into_owned();
        assert!(pdf.contains("Park") && !pdf.contains("Caf"));
        fs::write(&file, "existing").unwrap();
        for keypress in [Enter, Space] {
            click(app, "Export PDF");
            assert!(app.pending_export.is_some());
            assert!(!app.pending_export.as_ref().unwrap().column);
            frame(app, []);
            frame(app, key(Tab));
            frame(app, key(Tab));
            frame(app, key(keypress));
            assert!(app.pending_export.is_none());
            assert_eq!(fs::read_to_string(&file).unwrap(), "existing");
        }
        app.store.sheets[output].text = "Changed".into();
        frame(app, []);
        assert!(app.page_preview.is_none());
    });
}

#[test]
fn deleted_page_owns_shortcuts_and_confirmations() {
    run_in_profile(|app| {
        app.store.delete(1);
        app.store.save().unwrap();
        app.open_preview("cafe".into());
        frame(app, []);
        let shift = Mods::COMMAND | Mods::CTRL | Mods::SHIFT;
        for shortcut in [
            command(P),
            command(F),
            command(N),
            command(J),
            press(F2, Mods::NONE, false),
            press(Delete, shift, false),
            press(L, shift, false),
            press(S, shift, false),
            press(M, shift, false),
            text("x"),
        ] {
            let output = paint(app, [shortcut]);
            assert!(
                !output
                    .platform_output
                    .commands
                    .iter()
                    .any(|cmd| matches!(cmd, egui::OutputCommand::CopyText(_)))
            );
            assert!(app.preview.is_some() && app.page_preview.is_none() && app.copy.is_none());
            assert!(app.pending_delete.is_none() && app.switcher.is_none() && !app.page_find.open);
        }
        assert_eq!(app.store.current().text, "# Park\n6");
        for button in [Escape, Enter, Space] {
            app.trash_purge = Some(TrashPurge::Page("cafe".into()));
            frame(app, []);
            frame(app, []);
            frame(app, key(button));
            assert!(app.trash_purge.is_none());
            assert_eq!(app.store.trashed().len(), 1);
        }
        click(app, "Restore");
        assert_eq!(app.store.current().id, "cafe");
        assert!(app.preview.is_none());
        app.store.delete(app.store.active);
        app.store.save().unwrap();
        app.open_preview("cafe".into());
        click(app, "Delete forever…");
        click(app, "Delete forever");
        assert!(app.store.trashed().is_empty());
        assert_eq!(app.store.current().id, "park");
    });
}

#[test]
fn a_link_with_local_and_missing_names_needs_explicit_consent() {
    run_in_profile(|app| {
        let handle = app.store.current().handle.clone();
        let linked = format!("# Plan\n@{handle}.rate + @missing.tax");
        crate::links::push(linked.clone());
        frame(app, []);
        frame(app, []);
        assert_eq!(app.store.current().id, "park");
        frame(app, key(Escape));
        assert_eq!(app.store.sheets.len(), 2);
        assert!(app.incoming.is_empty());
        crate::links::push(linked.clone());
        click(app, "Use local matches");
        assert_eq!(app.store.current().text, linked);
    });
}

#[test]
fn deferring_a_conflict_does_not_pick_a_line_or_discard_a_copy() {
    run_in_profile(|app| {
        app.store.demo_line_conflict();
        app.store.save().unwrap();
        let pending = app.store.line_conflicts();
        assert_eq!(pending.len(), 1);
        click(app, "The other copy");
        assert_eq!(app.store.line_conflicts(), pending);
        frame(app, key(Escape));
        assert!(app.conflict.as_ref().unwrap().deferred);
        assert_eq!(app.store.line_conflicts(), pending);
        click(app, "Review changes");
        click(app, "Decide later");
        assert_eq!(app.store.line_conflicts(), pending);
        click(app, "Review changes");
        click(app, "Keep both");
        assert!(app.store.line_conflicts().is_empty());
        assert_eq!(app.store.current().id, "park");
        let saved = crate::sheets::Store::open_library();
        assert!(
            saved
                .sheets
                .iter()
                .any(|s| s.id == "park" && s.text.contains("ferry = 50"))
        );
        assert!(
            saved
                .sheets
                .iter()
                .any(|s| s.id != "park" && s.text.contains("ferry = 60"))
        );
    });
}

#[test]
fn an_outside_click_leaves_both_lines_pending_until_a_choice_is_saved() {
    run_in_profile(|app| {
        app.store.demo_line_conflict();
        app.store.save().unwrap();
        let pending = app.store.line_conflicts();
        click(app, "This copy");
        let pos = egui::pos2(36.0, 40.0);
        for pressed in [true, false] {
            frame(
                app,
                [
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Mods::NONE,
                    },
                ],
            );
        }
        assert!(app.conflict.as_ref().unwrap().deferred);
        assert_eq!(app.store.line_conflicts(), pending);
        click(app, "Review changes");
        click(app, "The other copy");
        click(app, "Save choice");
        assert!(app.store.line_conflicts().is_empty());
        assert!(app.store.current().text.contains("ferry = 60"));
    });
}
