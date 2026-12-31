//! The Sync section shares the Settings header, scroll area and focus boundary.
use super::session::{CLIPBOARD_NOTE, Chip, Screen, Session, Work, now_secs, opened_label};
use crate::design;
use crate::settings;
use crate::sheets::Store;
use crate::theme::token::*;
use crate::theme::{self, Theme};
use eframe::egui::{self, CornerRadius, RichText, Stroke, pos2, vec2};
use std::time::{Duration, Instant};

pub fn embed(
    ui: &mut egui::Ui,
    theme: &Theme,
    session: &mut Session,
    store: &Store,
) -> Option<String> {
    if !session.progress().is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.spinner();
            heading(ui, theme, session.progress());
        });
        return None;
    }
    if session.frozen()
        && !matches!(
            session.screen,
            Screen::Rename | Screen::RenameVault | Screen::Waiting
        )
    {
        ui.visuals_mut().disabled_alpha = 1.0;
        ui.disable();
    }
    if session.move_pending().is_some() {
        settings::group(ui, theme, "Move this page?", |ui| {
            move_body(ui, theme, session)
        });
        return None;
    }
    if matches!(session.screen, Screen::Home | Screen::Ready) {
        home(ui, theme, session, store);
        return None;
    }
    if session.screen == Screen::Closed {
        return None;
    }
    if session.screen == Screen::PagesHere
        && !session.lock_settled()
        && session.first_locked().is_some()
    {
        session.screen = Screen::Locked;
    }
    let mut unlock = None;
    settings::card(ui, theme, |ui| {
        heading(ui, theme, &screen_heading(session));
        unlock = body(ui, theme, session);
    });
    unlock
}

fn heading(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    ui.label(
        RichText::new(text)
            .size(TYPE_TITLE)
            .color(theme.text())
            .strong(),
    );
}

fn screen_heading(session: &Session) -> String {
    match session.screen {
        Screen::Intro | Screen::Choice => "Sync is off".into(),
        Screen::PrintWords => "Print recovery words?".into(),
        Screen::Start => "Start fresh on this computer".into(),
        Screen::Words => "Save your recovery words".into(),
        Screen::Check => "Do these match your paper?".into(),
        Screen::Ready | Screen::Home => session.vault_name().to_string(),
        Screen::Invite => "Add a phone or computer".into(),
        Screen::Join => "Join your synced pages".into(),
        Screen::Scan => "Scan the code".into(),
        Screen::Waiting => "Approve on your other device".into(),
        Screen::Match => "Do these match?".into(),
        Screen::Approve => approve_heading(session),
        Screen::Recover => "Use your recovery words".into(),
        Screen::OffAsk | Screen::OffFailed => "Turn sync off on this computer?".into(),
        Screen::RemoveAsk => device_heading(session, "Remove"),
        Screen::Removed => "Sync is paused".into(),
        Screen::PagesHere => "Pages already on this computer".into(),
        Screen::Locked => format!("{} is locked", session.locked_title()),
        Screen::Clash => {
            let title = session
                .clash()
                .map(|clash| clash.title.clone())
                .unwrap_or_else(|| "This page".into());
            format!("{title} is on both sides")
        }
        Screen::Rename => device_heading(session, "Rename"),
        Screen::RenameVault => "Rename synced pages".into(),
        Screen::PassSet => "Choose a passphrase".into(),
        Screen::PassEnter => "Enter the passphrase".into(),
        Screen::Keyring => "Set up your keyring".into(),
        Screen::KeyUnread => "Sync couldn't open its key".into(),
        Screen::Closed => String::new(),
    }
}

fn approve_heading(session: &Session) -> String {
    let name = session.pending_label();
    if name.is_empty() {
        "Is this your phone or computer?".into()
    } else {
        format!("Is this {name}?")
    }
}

fn device_heading(session: &Session, verb: &str) -> String {
    match session
        .devices()
        .into_iter()
        .find(|row| row.id == session.removing())
    {
        Some(row) if row.here => format!("{verb} this computer"),
        Some(row) if verb == "Remove" => format!("Remove “{}” from sync?", row.name),
        Some(row) => format!("{verb} “{}”", row.name),
        None => "Device no longer linked".into(),
    }
}

fn list_notice(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) {
    let sentence = session.list_change_sentence_now();
    settings::group(ui, theme, "List changed", |ui| {
        ui.label(
            RichText::new(sentence)
                .size(TYPE_BODY)
                .color(theme.warning()),
        );
        settings::caption(
            ui,
            theme,
            "Sync is still on. This note does not stop pages from saving.",
        );
        ui.add_space(theme::token::SPACE_3);
        if design::quiet(ui, theme, "Got it").clicked() {
            session.ack_list();
        }
    });
}

fn body(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    let screen = session.screen;
    match screen {
        Screen::Intro | Screen::Choice => intro(ui, theme, session),
        Screen::PrintWords => print_words(ui, theme, session),
        Screen::Start => start(ui, theme, session),
        Screen::Words => words(ui, theme, session),
        Screen::Check => check(ui, theme, session),
        Screen::Ready | Screen::Home => None,
        Screen::Invite => invite(ui, theme, session),
        Screen::Join => join(ui, theme, session),
        Screen::Scan => scan(ui, theme, session),
        Screen::Waiting => waiting(ui, theme, session),
        Screen::Match => matching(ui, theme, session),
        Screen::Approve => approve(ui, theme, session),
        Screen::Recover => recover(ui, theme, session),
        Screen::OffAsk => off(ui, theme, session, false),
        Screen::OffFailed => off(ui, theme, session, true),
        Screen::RemoveAsk => remove_ask(ui, theme, session),
        Screen::Removed => removed(ui, theme, session),
        Screen::PagesHere => pages_here(ui, theme, session),
        Screen::Locked => locked(ui, theme, session),
        Screen::Clash => clash(ui, theme, session),
        Screen::Rename | Screen::RenameVault => rename(ui, theme, session),
        Screen::PassSet => passphrase(ui, theme, session, true),
        Screen::PassEnter => passphrase(ui, theme, session, false),
        Screen::Keyring => keyring(ui, theme, session),
        Screen::KeyUnread => key_unread(ui, theme, session),
        Screen::Closed => None,
    }
}

fn para(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    ui.label(
        RichText::new(text)
            .size(theme::token::TYPE_BODY)
            .color(theme.dim),
    );
    ui.add_space(SPACE_2);
}

fn hint(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    ui.label(
        RichText::new(text)
            .size(theme::token::TYPE_CAPTION)
            .color(theme.text_muted()),
    );
    ui.add_space(SPACE_1);
}

fn err(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    if text.is_empty() {
        return;
    }
    ui.label(
        RichText::new(text)
            .size(theme::token::TYPE_BODY)
            .color(theme.danger()),
    );
    ui.add_space(SPACE_2);
}

fn progress(ui: &mut egui::Ui, theme: &Theme, step: usize) {
    ui.horizontal_wrapped(|ui| {
        field_label(ui, theme, &format!("Step {step} of 4"));
        for i in 1..=4 {
            let fill = if i <= step { theme.accent } else { theme.hover };
            let (rect, _) = ui.allocate_exact_size(vec2(24.0, 4.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, CornerRadius::same(2), fill);
        }
    });
    ui.add_space(SPACE_2);
}

enum CardMark {
    First,
    Join,
    Recover,
    Bring,
    Leave,
}

fn card(ui: &mut egui::Ui, theme: &Theme, mark: CardMark, heading: &str, detail: &str) -> bool {
    let width = ui.available_width();
    // The words wrap between the tile and the chevron. On one line they ran
    // over the chevron and out of the card in a narrow window.
    let room = (width - 60.0 - 36.0).max(80.0);
    let heading = ui.painter().layout(
        heading.to_string(),
        egui::FontId::proportional(theme::token::TYPE_BODY),
        theme.foreground,
        room,
    );
    let detail = ui.painter().layout(
        detail.to_string(),
        egui::FontId::proportional(theme::token::TYPE_CAPTION),
        theme.dim,
        room,
    );
    let words = heading.size().y + 4.0 + detail.size().y;
    let height = (words + 2.0 * SPACE_3).max(2.0 * HIT);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), heading.text())
    });
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        CornerRadius::same(theme::token::RADIUS_MD),
        if response.hovered() {
            theme.hover
        } else {
            theme.background
        },
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(theme::token::RADIUS_MD),
        Stroke::new(1.0, theme.border()),
        egui::StrokeKind::Inside,
    );
    let tile = egui::Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.center().y - 18.0),
        vec2(36.0, 36.0),
    );
    painter.rect_filled(
        tile,
        CornerRadius::same(theme::token::RADIUS_MD),
        theme.surface(),
    );
    paint_mark(painter, mark, tile.center(), theme.accent);
    let top = rect.center().y - words / 2.0;
    let below = top + heading.size().y + 4.0;
    painter.galley(pos2(rect.left() + 60.0, top), heading, theme.foreground);
    painter.galley(pos2(rect.left() + 60.0, below), detail, theme.dim);
    let tip = rect.right_center() + vec2(-18.0, 0.0);
    painter.line_segment(
        [tip + vec2(-5.0, -5.0), tip],
        Stroke::new(1.5, theme.text_muted()),
    );
    painter.line_segment(
        [tip + vec2(-5.0, 5.0), tip],
        Stroke::new(1.5, theme.text_muted()),
    );
    ui.add_space(SPACE_2);
    response.clicked()
}

fn paint_mark(painter: &egui::Painter, mark: CardMark, at: egui::Pos2, color: egui::Color32) {
    let stroke = Stroke::new(1.5, color);
    match mark {
        CardMark::Recover => {
            painter.circle_stroke(at + vec2(-4.0, 0.0), 4.0, stroke);
            painter.line_segment([at, at + vec2(8.0, 0.0)], stroke);
            painter.line_segment([at + vec2(6.0, 0.0), at + vec2(6.0, 4.0)], stroke);
        }
        CardMark::First => {
            painter.line_segment([at + vec2(0.0, -8.0), at + vec2(6.0, 0.0)], stroke);
            painter.line_segment([at + vec2(6.0, 0.0), at + vec2(0.0, 8.0)], stroke);
            painter.line_segment([at + vec2(0.0, 8.0), at + vec2(-6.0, 0.0)], stroke);
            painter.line_segment([at + vec2(-6.0, 0.0), at + vec2(0.0, -8.0)], stroke);
        }
        CardMark::Join => {
            painter.line_segment([at + vec2(-8.0, -3.0), at + vec2(6.0, -3.0)], stroke);
            painter.line_segment([at + vec2(2.0, -7.0), at + vec2(8.0, -3.0)], stroke);
            painter.line_segment([at + vec2(2.0, 1.0), at + vec2(8.0, -3.0)], stroke);
            painter.line_segment([at + vec2(8.0, 3.0), at + vec2(-6.0, 3.0)], stroke);
            painter.line_segment([at + vec2(-2.0, -1.0), at + vec2(-8.0, 3.0)], stroke);
            painter.line_segment([at + vec2(-2.0, 7.0), at + vec2(-8.0, 3.0)], stroke);
        }
        CardMark::Bring => {
            painter.line_segment([at + vec2(-6.0, 2.0), at + vec2(0.0, -6.0)], stroke);
            painter.line_segment([at + vec2(6.0, 2.0), at + vec2(0.0, -6.0)], stroke);
            painter.line_segment([at + vec2(0.0, -6.0), at + vec2(0.0, 8.0)], stroke);
        }
        CardMark::Leave => {
            painter.circle_stroke(at, 7.0, stroke);
        }
    }
}

fn intro(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    let lines = super::intro_lines();
    para(ui, theme, &format!("{} {}", lines[0], lines[1]));
    err(ui, theme, &session.error);
    for (mark, title, detail, route) in [
        (CardMark::First, "Start sync", lines[2], Screen::Start),
        (CardMark::Join, "Join with a code", lines[3], Screen::Join),
        (
            CardMark::Recover,
            "Use recovery words",
            "Open an existing set with your 12 words, without another device.",
            Screen::Recover,
        ),
    ] {
        if card(ui, theme, mark, title, detail) {
            session.start_setup(route);
        }
    }
    None
}

fn name_field(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) {
    field_label(ui, theme, "Name this computer");
    ui.add(
        egui::TextEdit::singleline(session.name_buf())
            .desired_width(f32::INFINITY)
            .hint_text("Omacus on this computer"),
    );
    hint(
        ui,
        theme,
        "Use a name you’ll recognize on your other devices.",
    );
}

fn start(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    progress(ui, theme, 1);
    para(
        ui,
        theme,
        "You’ll get 12 recovery words. Write them down before choosing which existing pages to sync.",
    );
    name_field(ui, theme, session);
    field_label(ui, theme, "Invite code");
    let access = session.access_buf();
    ui.add(
        egui::TextEdit::singleline(access)
            .password(proof_mask())
            .desired_width(f32::INFINITY)
            .hint_text("Code you were given"),
    );
    err(ui, theme, &session.error);
    hint(
        ui,
        theme,
        "Use your invitation to Omacus Sync, not a code from a linked device.",
    );
    if design::primary(ui, theme, "Continue").clicked() {
        let name = session.name_buf().clone();
        session.set_name(&name);
        session.ask(Work::ContinueAccess);
    }
    None
}

fn words(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    progress(ui, theme, 2);
    para(
        ui,
        theme,
        "These 12 words are the only way back in if you lose every device. Omacus never keeps a copy, and you won't see them again.",
    );
    if let Some(grid) = session.words_grid() {
        let columns = if ui.available_width() < 3.0 * (HIT * 4.0) {
            2
        } else {
            3
        };
        let words = egui::Grid::new(("sync-words", columns))
            .num_columns(columns)
            .min_col_width((ui.available_width() + SPACE_4) / columns as f32 - SPACE_4)
            .spacing([SPACE_4, SPACE_2]);
        words.show(ui, |ui| {
            for (i, word) in grid.iter().enumerate() {
                ui.label(
                    RichText::new(format!(
                        "{}. {}",
                        i + 1,
                        if proof_mask() { "······" } else { word }
                    ))
                    .size(theme::token::TYPE_BODY)
                    .color(theme.foreground)
                    .monospace(),
                );
                if (i + 1) % columns == 0 {
                    ui.end_row();
                }
            }
        });
    }
    ui.add_space(SPACE_2);
    ui.horizontal_wrapped(|ui| {
        let mut wrote = session.wrote();
        if design::toggle(ui, theme, &mut wrote).changed() {
            session.set_wrote(wrote);
        }
        // Wrapped beside the switch. Unwrapped, this line made the whole
        // card wider than a narrow window.
        ui.vertical(|ui| {
            ui.set_max_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    RichText::new("I wrote these down or printed them somewhere safe.")
                        .size(theme::token::TYPE_BODY)
                        .color(theme.foreground),
                )
                .wrap(),
            );
        });
    });
    ui.add_space(SPACE_2);
    err(ui, theme, &session.error);
    ui.horizontal_wrapped(|ui| {
        ui.add_enabled_ui(session.wrote(), |ui| {
            if design::primary(ui, theme, "I saved them").clicked() {
                session.go_check();
            }
        });
        if design::quiet(ui, theme, "Print…").clicked() {
            session.screen = Screen::PrintWords;
        }
        if design::quiet(ui, theme, "Copy").clicked()
            && let Err(error) = session.copy_words()
        {
            session.error = error;
        }
    });
    ui.add_space(SPACE_2);
    hint(ui, theme, CLIPBOARD_NOTE);
    None
}

fn print_words(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    para(
        ui,
        theme,
        "Print sends all 12 words to the default printer. Anyone with these words can open your synced pages. Only use a printer you control.",
    );
    ui.horizontal_wrapped(|ui| {
        if design::quiet(ui, theme, "Cancel").clicked() {
            session.go_back();
        }
        if design::primary(ui, theme, "Print").clicked() {
            session.go_back();
            if let Err(error) = session.print_words() {
                session.error = error;
            }
        }
    });
    None
}

fn check(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    progress(ui, theme, 3);
    let asks = session.asks();

    para(
        ui,
        theme,
        &format!(
            "Pick word {}, word {}, and word {}.",
            asks[0], asks[1], asks[2]
        ),
    );
    err(ui, theme, &session.error);
    for (which, n) in asks.into_iter().enumerate() {
        ui.label(
            RichText::new(format!("Word {n}"))
                .size(theme::token::TYPE_LABEL)
                .color(theme.foreground),
        );
        let choices = session.choice_list(which).to_vec();
        // Each row used the same automatic ids, so a click landed on another
        // row and the word that was tapped did not stay marked. The id is on
        // the row, not on each word: a word in its own box could not move to
        // the next line, and the last one was set one letter to a line.
        ui.push_id(which, |ui| {
            ui.horizontal_wrapped(|ui| {
                for word in choices {
                    let picked = session.picked(which) == Some(word.as_str());
                    let label = if proof_mask() { "······" } else { &word };
                    let button = if picked {
                        design::primary(ui, theme, label)
                    } else {
                        design::quiet(ui, theme, label)
                    };
                    if button.clicked() {
                        session.pick(which, &word);
                    }
                }
            });
        });
        ui.add_space(SPACE_1);
    }
    if design::primary(ui, theme, "These match").clicked() {
        session.ask(Work::Confirm);
    }
    None
}

fn pages_here(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    let count = session.pages().len();
    let noun = if count == 1 { "page" } else { "pages" };
    para(
        ui,
        theme,
        &format!(
            "{count} {noun} on this computer. Choose what to do with the unlocked pages. You can move individual pages later from their page menus."
        ),
    );
    if card(
        ui,
        theme,
        CardMark::Bring,
        "Bring these pages into sync",
        "Keep the files here and include them in the encrypted copy for linked devices.",
    ) {
        session.ask(Work::Bring);
    }
    if card(
        ui,
        theme,
        CardMark::Leave,
        "Leave them on this computer",
        "Keep these files local. Pages already in sync can still appear here.",
    ) {
        session.ask(Work::LeaveFiles);
    }
    err(ui, theme, &session.error);
    None
}

fn locked(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    para(
        ui,
        theme,
        "This page is locked with a password on this computer. That password is not a sync key. Unlock it to bring it into sync, or leave it here. The password never leaves this computer.",
    );
    let mut unlock = None;
    ui.horizontal_wrapped(|ui| {
        if design::primary(ui, theme, "Unlock").clicked() {
            unlock = session.first_locked().map(str::to_string);
            session.close_screen();
        }
        if design::quiet(ui, theme, "Leave it here").clicked() {
            session.leave_locked();
        }
    });
    unlock
}

fn clash(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    let title_text = session
        .clash()
        .map(|clash| clash.title.clone())
        .unwrap_or_else(|| "This page".into());

    para(
        ui,
        theme,
        "A page here has the same name as a different synced page. Keep both to sync this file too, or leave it on this computer.",
    );
    para(
        ui,
        theme,
        &format!(
            "Keep both changes the first line of the file here to “{title_text}, this computer”."
        ),
    );
    ui.horizontal_wrapped(|ui| {
        if design::primary(ui, theme, "Keep both").clicked() {
            session.ask(Work::KeepBoth);
        }
        if design::quiet(ui, theme, "Leave this file here").clicked() {
            session.ask(Work::LeaveClash);
        }
    });
    err(ui, theme, &session.error);
    None
}

fn scan(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    para(
        ui,
        theme,
        "Enter the code from your other device on this computer.",
    );
    if design::quiet(ui, theme, "Type the code").clicked() {
        session.type_instead();
    }
    None
}

fn exchange_label(elapsed: Option<Duration>) -> String {
    let Some(elapsed) = elapsed else {
        return "No server exchange confirmed this session".into();
    };
    let minutes = elapsed.as_secs() / 60;
    match minutes {
        0 => "Last server exchange: just now".into(),
        1..60 => format!("Last server exchange: {minutes} min ago"),
        60..1440 => format!("Last server exchange: {} h ago", minutes / 60),
        _ => format!("Last server exchange: {} d ago", minutes / 1440),
    }
}

fn home(ui: &mut egui::Ui, theme: &Theme, session: &mut Session, store: &Store) {
    session.observe_list();
    let linked = store
        .sheets
        .iter()
        .filter(|sheet| session.in_set(&sheet.id))
        .count();
    let local = store.sheets.len() - linked;
    let offline = session.chip(Instant::now()) == Chip::Offline;
    let retry = offline || !session.error.is_empty();
    let ready = session.screen == Screen::Ready;
    settings::card(ui, theme, |ui| {
        if ready {
            progress(ui, theme, 4);
        }
        ui.horizontal_wrapped(|ui| {
            heading(ui, theme, session.vault_name());
            if design::quiet(ui, theme, "Rename…").clicked() {
                session.rename_vault();
            }
        });
        ui.label(
            RichText::new(format!(
                "Pages on this computer:  {linked} linked  ·  {local} local"
            ))
            .size(TYPE_BODY)
            .color(theme.dim),
        );
        let saved = store.directory().is_some() && !store.has_unsaved();
        ui.horizontal_wrapped(|ui| {
            let label = if saved {
                "Saved here"
            } else {
                "Local save not confirmed"
            };
            let ink = if saved { theme.text() } else { theme.warning() };
            ui.label(RichText::new(label).size(TYPE_BODY).color(ink));
            field_label(ui, theme, &exchange_label(session.last_exchange()));
        });
        if !session.notice.is_empty() {
            ui.label(
                RichText::new(&session.notice)
                    .size(TYPE_BODY)
                    .color(theme.warning()),
            );
        }
        if offline {
            ui.label(
                RichText::new("Offline. Changes can sync when you reconnect.")
                    .size(TYPE_BODY)
                    .color(theme.warning()),
            );
        } else if session.is_dirty() {
            field_label(ui, theme, "Changes waiting to sync");
        }
        if !offline || !session.error.starts_with("Offline") {
            err(ui, theme, &session.error);
        }
        if session.needs_key_save() {
            para(
                ui,
                theme,
                "Approval sent. The key on this computer still needs to be saved.",
            );
            if design::primary(ui, theme, "Save the key again").clicked() {
                session.ask(Work::SaveKey);
            }
        }
        ui.horizontal_wrapped(|ui| {
            if design::quiet(ui, theme, if retry { "Try again" } else { "Sync now" }).clicked() {
                session.ask(Work::SyncNow);
            }
            if ui
                .add_enabled_ui(!offline, |ui| {
                    design::primary(ui, theme, "Add a phone or computer…")
                })
                .inner
                .clicked()
            {
                session.ask(Work::StartInvite);
            }
            if ready && design::quiet(ui, theme, "Done").clicked() {
                session.done();
            }
        });
        field_label(
            ui,
            theme,
            "A server exchange doesn’t confirm another device has your edits.",
        );
    });
    if session.waiting() && design::quiet(ui, theme, "Review waiting device…").clicked() {
        session.open_approve();
    }
    if !session.list_note_text().is_empty() {
        list_notice(ui, theme, session);
    }
    settings::group(ui, theme, "Devices", |ui| {
        let mut rows = session.devices();
        rows.sort_by_key(|row| !row.here);
        if rows.is_empty() {
            para(ui, theme, "No device list available. Try Sync now.");
        }
        for (i, row) in rows.iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            ui.push_id(&row.id, |ui| {
                let across = ui.available_width() > HIT * 12.0;
                let layout = if across {
                    egui::Layout::left_to_right(egui::Align::Center)
                } else {
                    egui::Layout::top_down(egui::Align::Min)
                };
                ui.allocate_ui_with_layout(vec2(ui.available_width(), HIT), layout, |ui| {
                    ui.vertical(|ui| {
                        if across {
                            ui.set_width(ui.available_width() - HIT * 6.0);
                        }
                        ui.spacing_mut().item_spacing.y = SPACE_1;
                        ui.label(
                            RichText::new(&row.name)
                                .size(TYPE_LABEL)
                                .color(theme.text())
                                .strong(),
                        );
                        if row.here {
                            ui.label(
                                RichText::new("This computer")
                                    .size(TYPE_CAPTION)
                                    .color(theme.accent),
                            );
                        } else if let Some(seen) = row.seen {
                            field_label(ui, theme, &opened_label(now_secs(), seen));
                        } else {
                            field_label(ui, theme, "Linked device");
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if design::quiet(ui, theme, "Rename…").clicked() {
                            session.begin_rename(&row.id);
                        }
                        if !row.here
                            && ui
                                .add_enabled_ui(!offline, |ui| design::quiet(ui, theme, "Remove…"))
                                .inner
                                .clicked()
                        {
                            session.ask_remove(&row.id);
                        }
                    });
                });
            });
        }
    });
    if design::quiet(ui, theme, "Turn sync off on this computer…").clicked() {
        session.ask_off();
    }
}

fn invite(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    if !session.invite_open() {
        para(ui, theme, "This code is no longer available.");
        err(ui, theme, &session.error);
        if design::primary(ui, theme, "Get a new code").clicked() {
            session.ask(Work::StartInvite);
        }
        return None;
    }
    para(
        ui,
        theme,
        "On your other device, open Sync and join with this code. It works once, for about 5 minutes. Only share it with a device you control.",
    );
    ui.horizontal_wrapped(|ui| {
        let invite = if proof_mask() {
            "····-····-····".to_string()
        } else {
            session.invite_code().to_string()
        };
        ui.label(
            RichText::new(invite)
                .size(theme::token::TYPE_DISPLAY)
                .color(theme.foreground)
                .monospace(),
        );
        if design::quiet(ui, theme, "Copy").clicked()
            && let Err(error) = session.copy_invite()
        {
            session.error = error;
        }
    });
    err(ui, theme, &session.error);
    hint(
        ui,
        theme,
        "Waiting for your other device. You’ll compare six digits and four words before approving.",
    );
    if !proof_mask()
        && let Ok(modules) = session.invite_modules()
    {
        let side = (modules.len() as f32).sqrt() as usize;
        let cell = 4.0;
        let (rect, _) = ui.allocate_exact_size(
            vec2(side as f32 * cell, side as f32 * cell),
            egui::Sense::hover(),
        );
        for y in 0..side {
            for x in 0..side {
                if modules.get(y * side + x) == Some(&true) {
                    let r = egui::Rect::from_min_size(
                        rect.min + vec2(x as f32 * cell, y as f32 * cell),
                        vec2(cell, cell),
                    );
                    ui.painter()
                        .rect_filled(r, CornerRadius::ZERO, theme.foreground);
                }
            }
        }
    }
    ui.add_space(SPACE_2);
    if !proof_mask() {
        field_label(ui, theme, "Or scan with your phone.");
    }
    None
}

fn join(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    para(
        ui,
        theme,
        "On a linked device, open Sync → Add a phone or computer. Enter its one-time code here.",
    );
    field_label(ui, theme, "Join code");
    ui.add(
        egui::TextEdit::singleline(session.join_buf())
            .password(proof_mask())
            .desired_width(f32::INFINITY)
            .hint_text("12 characters"),
    );
    name_field(ui, theme, session);
    para(
        ui,
        theme,
        "After approval, compare the digits and words. You’ll choose whether to include the files already here.",
    );
    err(ui, theme, &session.error);
    if design::primary(ui, theme, "Join").clicked() {
        let name = session.name_buf().clone();
        session.set_name(&name);
        session.ask(Work::SubmitJoin);
    }
    None
}

fn proof_mask() -> bool {
    std::env::var_os("OMACUS_E2E_SHOT_DIR").is_some()
        || std::env::var_os("OMACUS_SCREENSHOT").is_some()
}

fn shown_numbers(session: &Session) -> String {
    if proof_mask() || session.preview_masked() {
        "······".to_string()
    } else {
        session.numbers()
    }
}

fn shown_words(session: &Session) -> String {
    if proof_mask() || session.preview_masked() {
        "···· ···· ···· ····".to_string()
    } else {
        session.four_words()
    }
}

fn waiting(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    para(
        ui,
        theme,
        "Look for these six digits and four words on your linked device. Approve there only if both match.",
    );
    ui.label(
        RichText::new(shown_numbers(session))
            .size(theme::token::TYPE_DISPLAY)
            .color(theme.foreground)
            .monospace(),
    );
    para(ui, theme, &shown_words(session));
    err(ui, theme, &session.error);
    ui.horizontal_wrapped(|ui| {
        if design::quiet(ui, theme, "Cancel").clicked() {
            session.choose_join();
        }
        if !session.error.is_empty()
            && !session.frozen()
            && design::quiet(ui, theme, "Try again").clicked()
        {
            session.ask(Work::Poll);
        }
    });
    None
}

fn matching(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    para(
        ui,
        theme,
        "The same six numbers and the same four words should be on your other phone or computer.",
    );
    ui.label(
        RichText::new(shown_numbers(session))
            .size(theme::token::TYPE_DISPLAY)
            .color(theme.foreground)
            .monospace(),
    );
    para(ui, theme, &shown_words(session));
    ui.horizontal_wrapped(|ui| {
        if design::primary(ui, theme, "These match").clicked() {
            session.choose_setup_pages(Work::AcceptMatch);
        }
        if design::quiet(ui, theme, "Cancel").clicked() {
            session.choose_join();
        }
    });
    err(ui, theme, &session.error);
    None
}

fn approve(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    para(
        ui,
        theme,
        "It wants to open your pages. The same six numbers and the same four words should be on that screen. Those numbers only check this step. Tap Yes, approve it only if they match.",
    );
    ui.label(
        RichText::new(shown_numbers(session))
            .size(theme::token::TYPE_DISPLAY)
            .color(theme.foreground)
            .monospace(),
    );
    para(ui, theme, &shown_words(session));
    err(ui, theme, &session.error);
    let note = session.copy_note();
    if !note.is_empty() {
        para(ui, theme, note);
    }
    let readable = session.request_readable();
    ui.horizontal_wrapped(|ui| {
        if readable && design::primary(ui, theme, "Yes, approve it").clicked() {
            session.ask(Work::Approve);
        }
        if design::quiet(ui, theme, "No").clicked() {
            session.ask(Work::Deny);
        }
    });
    None
}

fn recover(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    para(
        ui,
        theme,
        "Type or paste all 12 words. Numbers and capitals are fine. You’ll choose which files to include before opening your synced pages.",
    );
    hint(
        ui,
        theme,
        "Recovery can miss changes made after removing a device. If you still have a linked device, join with a code instead.",
    );
    name_field(ui, theme, session);
    field_label(ui, theme, "Recovery words");
    let phrase = session.phrase_buf();
    ui.add(
        egui::TextEdit::multiline(phrase)
            .password(proof_mask())
            .desired_width(f32::INFINITY)
            .desired_rows(4),
    );
    err(ui, theme, &session.error);
    if design::primary(ui, theme, "Open my pages").clicked() {
        let name = session.name_buf().clone();
        session.set_name(&name);
        session.choose_setup_pages(Work::Recover);
    }
    None
}

fn off(ui: &mut egui::Ui, theme: &Theme, session: &mut Session, failed: bool) -> Option<String> {
    para(
        ui,
        theme,
        &format!(
            "“{}” leaves the device list. Your files stay here, but later edits won’t sync. Other devices keep their copies. If this is your last device, keep your 12 recovery words to get back in.",
            session.self_name
        ),
    );
    err(ui, theme, &session.error);
    if failed {
        hint(
            ui,
            theme,
            "Turning off only here leaves this computer on the list. Changes waiting to sync won’t be sent.",
        );
    }
    ui.horizontal_wrapped(|ui| {
        let label = if failed { "Try again" } else { "Turn sync off" };
        if design::danger(ui, theme, label).clicked() {
            session.ask(Work::TurnOff);
        }
        if failed && design::quiet(ui, theme, "Just turn off here").clicked() {
            session.turn_off_here();
        }
        if design::quiet(ui, theme, "Not now").clicked() {
            session.show_home();
        }
    });
    None
}

fn remove_ask(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    let id = session.removing().to_string();
    if !session
        .devices()
        .iter()
        .any(|row| row.id == id && !row.here)
    {
        para(
            ui,
            theme,
            "This device is no longer on the list here. Check Sync for any pending changes.",
        );
        err(ui, theme, &session.error);
        if design::quiet(ui, theme, "Back to devices").clicked() {
            session.show_home();
        }
        return None;
    }
    para(
        ui,
        theme,
        "It stops getting new pages and edits. Files it already saved stay readable there. This computer and your other linked devices keep syncing.",
    );
    ui.horizontal_wrapped(|ui| {
        if design::danger(ui, theme, "Remove").clicked() {
            session.ask(Work::RemoveDevice(id));
        }
        if design::quiet(ui, theme, "Keep it").clicked() {
            session.show_home();
        }
    });
    err(ui, theme, &session.error);
    None
}

fn removed(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    para(
        ui,
        theme,
        "This computer isn’t on the device list. Existing files stay here and new edits won’t sync. The Sync button in the sidebar stays available. Join again with a code from a linked device, or check the list again.",
    );
    err(ui, theme, &session.error);
    ui.horizontal_wrapped(|ui| {
        if design::primary(ui, theme, "Join again").clicked() {
            session.choose_join();
        }
        if design::quiet(ui, theme, "Check again").clicked() {
            session.ask(Work::CheckAgain);
        }
    });
    None
}

fn keyring(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    para(
        ui,
        theme,
        "The key store on this computer is not unlocked. Set it up once. After that, Omacus does not ask for a password when this app opens.",
    );
    para(
        ui,
        theme,
        "This leaves the key store without a password. Omacus can open it again without asking. A password on the key store asks again every time.",
    );
    err(ui, theme, &session.error);
    ui.horizontal_wrapped(|ui| {
        if design::primary(ui, theme, "Set up the key store").clicked() {
            session.ask(Work::PrepareKeyring);
        }
        if design::quiet(ui, theme, "Use a passphrase instead").clicked() {
            session.choose_passphrase();
        }
    });
    None
}

fn key_unread(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    para(
        ui,
        theme,
        "Sync is still set up on this computer, and your pages are here. Omacus could not read the sync key from the key store this time.",
    );
    err(ui, theme, &session.error);
    ui.horizontal_wrapped(|ui| {
        if design::primary(ui, theme, "Try again").clicked() {
            session.ask(Work::LoadKey);
        }
        if design::quiet(ui, theme, "Not now").clicked() {
            session.not_now();
        }
    });
    None
}

fn passphrase(
    ui: &mut egui::Ui,
    theme: &Theme,
    session: &mut Session,
    setting: bool,
) -> Option<String> {
    if !setting && design::quiet(ui, theme, "Not now").clicked() {
        session.back_from_pass();
        return None;
    }
    if setting {
        let note = session.key_note().to_string();
        if !note.is_empty() {
            para(ui, theme, &note);
        }
        para(
            ui,
            theme,
            "This computer keeps the sync key in a file locked with a passphrase. You type it when sync starts here. Omacus does not keep the passphrase.",
        );
    } else {
        para(
            ui,
            theme,
            "Type the passphrase to open sync on this computer.",
        );
    }
    err(ui, theme, &session.error);
    field_label(ui, theme, "Passphrase");
    let pass = session.pass_buf();
    ui.add(
        egui::TextEdit::singleline(pass)
            .password(true)
            .desired_width(f32::INFINITY)
            .hint_text(if setting { "At least 8 characters" } else { "" }),
    );
    ui.add_space(SPACE_2);
    if setting {
        field_label(ui, theme, "Type it again");
        let again = session.pass_again();
        ui.add(
            egui::TextEdit::singleline(again)
                .password(true)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(SPACE_2);
    }
    let label = if setting { "Continue" } else { "Open sync" };
    if design::primary(ui, theme, label).clicked() {
        session.ask(Work::SubmitPass);
    }
    None
}

fn rename(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) -> Option<String> {
    if session.screen == Screen::Rename
        && !session
            .devices()
            .iter()
            .any(|row| row.id == session.removing())
    {
        para(ui, theme, "This device can no longer be renamed.");
        return None;
    }
    field_label(ui, theme, "Name shown on linked devices");
    let field =
        ui.add(egui::TextEdit::singleline(session.rename_buf()).desired_width(f32::INFINITY));
    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    err(ui, theme, &session.error);
    ui.horizontal_wrapped(|ui| {
        let valid = !session.rename_buf().trim().is_empty() && !session.frozen();
        if valid && enter
            || ui
                .add_enabled_ui(valid, |ui| design::primary(ui, theme, "Save"))
                .inner
                .clicked()
        {
            let name = session.rename_buf().clone();
            session.ask(Work::SaveRename(name));
        }
        if design::quiet(ui, theme, "Cancel").clicked() {
            session.go_back();
        }
    });
    None
}

fn move_body(ui: &mut egui::Ui, theme: &Theme, session: &mut Session) {
    let inside = session.move_pending().is_some_and(|ask| ask.inside);
    let title_text = session
        .move_pending()
        .map(|ask| ask.title.clone())
        .unwrap_or_default();
    let name = session.vault_name().to_string();
    if inside {
        para(
            ui,
            theme,
            &format!("Move \u{201c}{title_text}\u{201d} into {name}?"),
        );
        para(
            ui,
            theme,
            "Linked devices can receive this page and later edits. A local file stays here. You can move it back.",
        );
    } else {
        para(
            ui,
            theme,
            &format!("Move \u{201c}{title_text}\u{201d} out of {name}?"),
        );
        para(
            ui,
            theme,
            &format!(
                "It stays on this computer. Other phones and computers take it out of {name}. The copy already there stays there and will not get later changes. Nothing is deleted. You can move it back."
            ),
        );
    }
    ui.horizontal_wrapped(|ui| {
        if design::primary(ui, theme, "Move").clicked() {
            session.ask(Work::ConfirmMove);
        }
        if design::quiet(ui, theme, "Not now").clicked() {
            session.cancel_move();
        }
    });
}

fn field_label(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    ui.label(
        RichText::new(text)
            .size(theme::token::TYPE_CAPTION)
            .color(theme.text_muted()),
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn paused_and_list_change_live_in_the_settings_card() {
        let src = include_str!("ui.rs");
        assert!(src.contains("Check again"));
        assert!(src.contains("Sync now"));
        assert!(src.contains("The Sync button in the sidebar stays"));
        assert!(src.contains("This note does not stop pages from saving."));
        let modal = format!("{}{}", "Modal::", "new");
        assert!(!src.contains(&modal), "sync still opens its own window");
    }
}
