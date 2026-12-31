//! One pass through the parity matrix against a relay on this machine.
//! Confirming the words and opening them again are the slow steps, so this
//! test does each of those once.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::keys;
use super::qr;
use super::session::{
    CLIPBOARD_SECS, Chip, LocalPages, PARITY_ROWS, Screen, Session, should_clear,
};

mod apple_peer;
mod mobile_peer;

const HARBOR_ID: &str = "p3";
const PARITY_PAGES: &[(&str, &str)] = &[
    ("trip", "Trip Budget\ndock fee 18\nmilk"),
    ("groceries", "Groceries\napples 4"),
    (HARBOR_ID, "Harbor notes\npier 12"),
];

#[test]
fn parity_page_ids_do_not_contain_recovery_words() {
    for &(id, _) in PARITY_PAGES {
        for &word in omacus_engine::sync_keys::recovery_words() {
            assert!(!id.contains(word), "page ID {id:?} contains {word:?}");
        }
    }
}

#[test]
fn parity_matrix_runs_end_to_end() {
    let mut covered = Vec::new();
    let (origin, invite_code) = start_relay();
    let dir = scratch("a");
    fs::create_dir_all(dir.join("sync")).unwrap();
    fs::write(
        dir.join("sync").join("book.json"),
        r#"{"account":"old","revision":2,"member":true}"#,
    )
    .unwrap();
    let mut a = Session::open(dir, &origin);

    a.open_intro();
    let intro = super::session::intro_lines().join(" ");
    assert!(intro.contains("encrypted on this computer"));
    assert!(intro.contains("12 recovery words"));
    assert!(intro.contains("link another phone or computer"));
    assert!(intro.contains("stay as files on this computer"));
    assert!(!intro.to_lowercase().contains("paused"));
    assert_eq!(a.chip(Instant::now()), Chip::Hidden);
    covered.push("explainer");

    a.begin_setup();
    assert_eq!(a.screen, Screen::Choice);
    covered.push("choice");

    a.choose_first();
    assert_eq!(a.screen, Screen::Start);
    assert_eq!(a.chip(Instant::now()), Chip::Hidden);
    covered.push("start");

    a.set_name("Harbor desk");
    a.set_access("not-a-code");
    let missed = a.continue_access().unwrap_err();
    assert_eq!(
        missed,
        "That invite code didn't work. Check it and try again."
    );
    covered.push("invite-only");

    a.set_access(&invite_code);
    a.continue_access().unwrap();
    assert_eq!(a.screen, Screen::Words);
    let words = a.words_grid().unwrap().clone();
    assert_eq!(words.len(), 12);
    let job = a.print_words().unwrap();
    assert!(job.path.is_none());
    assert_eq!(CLIPBOARD_SECS, 60);
    assert!(should_clear("one two", "one two"));
    assert!(!should_clear("one two", "one two three"));
    assert!(!should_clear("kept", ""));
    assert!(should_clear("K7QM-4R2P-9HNX", "K7QM-4R2P-9HNX"));
    assert!(!should_clear("typed over", "K7QM-4R2P-9HNX"));
    covered.push("words");

    a.set_wrote(false);
    a.go_check();
    assert_eq!(a.screen, Screen::Words);
    a.set_wrote(true);
    a.go_check();
    assert_eq!(a.screen, Screen::Check);
    assert!(a.asks().windows(2).all(|pair| pair[0] < pair[1]));
    for (i, n) in a.asks().into_iter().enumerate() {
        let real = words[n as usize - 1].as_str();
        assert!(a.choice_list(i).iter().any(|word| word == real));
    }
    a.pick(0, "nope");
    let wrong = a.confirm().unwrap_err();
    assert_eq!(
        wrong,
        format!(
            "That's not word {}. Look at your paper and try again.",
            a.asks()[0]
        )
    );
    for (i, n) in a.asks().into_iter().enumerate() {
        a.pick(i, &words[usize::from(n - 1)]);
    }
    covered.push("check");

    let (doc, pages) = library(PARITY_PAGES);
    a.adopt(LocalPages {
        doc,
        pages,
        locked: vec![HARBOR_ID.into()],
    });
    a.confirm().unwrap();
    assert_eq!(a.screen, Screen::PagesHere);
    assert_eq!(a.locked_title(), "Harbor notes");
    covered.push("pages-here");
    a.leave_locked();
    covered.push("locked");
    // A code can stop working between the initial check and the first upload.
    a.set_access("not-a-code");
    a.run_work(super::session::Work::Bring);
    let create_error = "That invite code didn't work. Check it and try again.";
    assert_eq!(a.error, create_error);
    a.poll().unwrap();
    assert_eq!(a.error, create_error);
    assert_eq!(a.chip(Instant::now()), Chip::Hidden);
    assert_eq!(a.screen, Screen::PagesHere);

    a.set_access(&invite_code);
    a.bring().unwrap();
    assert_eq!(a.screen, Screen::Ready);
    assert!(a.error.is_empty());
    covered.push("ready");
    assert_rule(&a, &words);
    assert!(a.leader_ok());

    a.done();
    a.set_socket_live(true);
    assert_eq!(a.chip(Instant::now()), Chip::Live);
    a.testing_busy(Duration::from_millis(200));
    assert_ne!(a.chip(Instant::now()), Chip::Syncing);
    a.testing_busy(Duration::from_secs(2));
    assert_eq!(a.chip(Instant::now()), Chip::Syncing);
    a.sync_now().ok();
    covered.push("chip");

    a.show_home();
    let mine = a
        .devices()
        .into_iter()
        .find(|row| row.here)
        .expect("this computer");
    a.ask_remove(&mine.id);
    assert_eq!(a.screen, Screen::Home);
    a.begin_rename(&mine.id);
    assert_eq!(a.screen, Screen::Rename);
    a.save_rename("Harbor desk").unwrap();
    assert!(
        a.devices()
            .iter()
            .any(|row| row.here && row.name == "Harbor desk")
    );
    covered.push("devices");
    a.start_invite().unwrap();
    let first_code = a.invite_code().to_string();
    let picture = qr::round_trip(a.invite_link()).unwrap();
    let (_relay, _account, scanned) = qr::parse_join(&picture).unwrap();
    assert_eq!(scanned, first_code);
    covered.push("scan");

    let mut denied = Session::open(scratch("denied"), &origin);
    denied.choose_join();
    covered.push("join");
    denied.open_scan();
    denied.type_instead();
    assert_eq!(denied.screen, Screen::Join);
    unsafe {
        std::env::set_var("OMACUS_SYNC_CAMERA", "off");
    }
    assert!(!denied.camera_open());
    unsafe {
        std::env::remove_var("OMACUS_SYNC_CAMERA");
    }
    denied.submit_join(&first_code).unwrap();
    assert_eq!(denied.screen, Screen::Waiting);
    a.poll_requests().unwrap();
    a.open_approve();
    assert_eq!(a.screen, Screen::Approve);
    assert_eq!(a.numbers(), denied.numbers());
    assert_eq!(a.four_words().split_whitespace().count(), 4);
    a.deny().unwrap();
    let refused = denied.poll().unwrap_err();
    assert_eq!(refused, "That phone or computer said no.");

    a.start_invite().unwrap();
    let code = a.invite_code().to_string();
    let (_origin, _account, parsed) = qr::parse_join(a.invite_link()).unwrap();
    assert_eq!(parsed, code);
    let mut b = Session::open(scratch("b"), &origin);
    b.set_name("Harbor phone");
    let payload = qr::round_trip(a.invite_link()).unwrap();
    b.submit_scanned(&payload).unwrap();
    a.poll_requests().unwrap();
    a.open_approve();
    assert_eq!(a.numbers(), b.numbers());
    assert_eq!(a.four_words(), b.four_words());
    let before = a.sent_count();
    a.fail_next_key_write();
    let missed = a.approve().unwrap_err();
    assert_eq!(
        missed,
        "The approval was sent. The key on this computer still needs to be saved."
    );
    assert!(a.approval_waiting());
    let sent = a.sent_count();
    assert!(sent > before);
    a.approve().unwrap();
    assert_eq!(a.sent_count(), sent);
    assert!(!a.approval_waiting());
    b.poll().unwrap();
    assert_eq!(b.screen, Screen::Match);
    b.accept_match().unwrap();
    assert!(b.page_text("trip").unwrap().contains("dock fee 18"));
    assert!(b.page_text(HARBOR_ID).is_none());
    covered.push("approve");
    covered.push("waiting");

    a.note_edit("trip", "Trip Budget\nmilk");
    a.sync_now().unwrap();
    b.sync_now().unwrap();
    let gone = b.page_text("trip").unwrap();
    assert!(!gone.contains("dock fee 18"));
    assert!(gone.contains("milk"));

    a.note_edit("trip", "Trip Budget\nmilk\nalpha berth");
    b.note_edit("trip", "Trip Budget\nmilk\nbeta berth");
    a.sync_now().unwrap();
    b.sync_now().unwrap();
    a.sync_now().unwrap();
    let merged = a.page_text("trip").unwrap().to_string();
    assert!(merged.contains("alpha berth"), "{merged}");
    assert!(merged.contains("beta berth"), "{merged}");
    assert!(!merged.contains("dock fee 18"), "{merged}");
    covered.push("merge");
    assert_rule(&a, &words);

    let (cdoc, cpages) = library(&[("localtrip", "Trip Budget\nfrom this computer")]);
    let mut clash = Session::open(scratch("clash"), &origin);
    clash.adopt(LocalPages {
        doc: cdoc,
        pages: cpages,
        locked: Vec::new(),
    });
    a.start_invite().unwrap();
    clash.set_name("Other desk");
    clash.submit_join(a.invite_code()).unwrap();
    a.poll_requests().unwrap();
    a.open_approve();
    assert_eq!(a.numbers(), clash.numbers());
    a.approve().unwrap();
    clash.poll().unwrap();
    clash.accept_match().unwrap();
    assert_eq!(clash.screen, Screen::Clash);
    clash.keep_both().unwrap();
    let renamed = clash
        .pages()
        .iter()
        .any(|(_, text)| text.starts_with("Trip Budget, this computer"));
    assert!(renamed);
    covered.push("clash");

    a.ensure_folder("trips", "Trips", None);
    a.set_place("trip", Some("trips"));
    assert_eq!(a.place_of("trip").as_deref(), Some("trips"), "before");
    a.sync_now().unwrap();
    b.sync_now().unwrap();
    assert_eq!(a.place_of("trip").as_deref(), Some("trips"), "a");
    assert_eq!(b.place_of("trip").as_deref(), Some("trips"), "b");
    covered.push("folders");

    a.unlock_page(HARBOR_ID);
    a.sync_now().unwrap();
    b.sync_now().unwrap();
    assert!(b.page_text(HARBOR_ID).unwrap().contains("pier 12"));
    assert_rule(&a, &words);
    assert_rule(&b, &words);

    a.delete_page("groceries");
    a.sync_now().unwrap();
    b.sync_now().unwrap();
    // A signed tombstone removes the page. Restore puts it back.
    assert!(b.page_text("groceries").is_none());
    a.restore_page("groceries", "Groceries\napples 4");
    a.sync_now().unwrap();
    b.sync_now().unwrap();
    assert!(b.page_text("groceries").unwrap().contains("apples 4"));
    covered.push("trash");

    let saved = origin.clone();
    a.set_origin("http://127.0.0.1:1");
    a.note_edit("trip", "Trip Budget\nmilk\nalpha berth\noffline marker 7");
    let offline = a.sync_now().unwrap_err();
    assert!(offline.starts_with("Offline"));
    assert_eq!(a.chip(Instant::now()), Chip::Offline);
    let outbox = fs::read(a.dir().join("sync").join("outbox.bin")).unwrap();
    let outbox_text = String::from_utf8_lossy(&outbox);
    assert!(!outbox_text.contains("offline marker 7"));
    assert!(!outbox_text.contains("pier 12"));
    assert!(
        fs::read_to_string(a.dir().join("pages").join("trip.txt"))
            .unwrap()
            .contains("offline marker 7")
    );
    covered.push("offline");
    a.set_origin(&saved);
    a.sync_now().unwrap();

    a.set_in_set("groceries", false);
    a.sync_now().unwrap();
    assert!(!a.in_set("groceries"));
    a.ask_set_move("groceries", "Groceries", true);
    a.confirm_move().unwrap();
    assert!(a.in_set("groceries"));
    covered.push("set");

    let bid = b
        .devices()
        .into_iter()
        .find(|row| row.here)
        .map(|row| row.id)
        .unwrap();
    a.remove_device(&bid).unwrap();
    b.sync_now().unwrap();
    // The server uses the same sentence when this device no longer
    // authenticates and when the mailbox is missing. That reply does not
    // pause sync. The pages stay, and Sync stays open.
    assert_eq!(b.chip(Instant::now()), Chip::NotSaved);
    assert!(!b.paused());
    assert!(b.entry_visible());
    assert_eq!(b.entry_label(), "Sync");
    assert!(b.page_text("trip").is_some());

    let copy = copy_dir(a.dir(), &scratch("off"));
    let mut offline_off = Session::open(copy.clone(), &origin);
    offline_off.set_origin("http://127.0.0.1:1");
    let still = offline_off.turn_off().unwrap_err();
    assert!(still.contains("still on the list"));
    assert!(still.contains("Try again"));
    offline_off.turn_off_here();
    assert!(!keys::path(&copy).exists());
    assert!(offline_off.chip(Instant::now()) == Chip::Hidden);
    let _ = copy;

    let phrase = words.join(" ");
    let mut recovered = Session::open(scratch("recovered"), &origin);
    recovered.set_phrase(&phrase);
    recovered.recover().unwrap();
    assert!(recovered.page_text("trip").is_some());
    assert!(recovered.phrase_buf().is_empty());
    covered.push("recover");
    assert_rule(&recovered, &words);

    let settings = a.dir().join("settings.toml");
    fs::write(&settings, "theme = \"dark\"\n").unwrap();
    let zip = a.dir().join("sync-backup.zip");
    crate::backup::export_library(a.dir(), Some(&settings), &zip).unwrap();
    let packed = fs::read(&zip).unwrap();
    let packed_text = String::from_utf8_lossy(&packed);
    assert!(!packed_text.contains("OMACUS-DEVICE"));
    assert!(packed_text.contains("Trip Budget") || packed.windows(11).any(|w| w == b"Trip Budget"));
    covered.push("export");

    let other_dir = a.dir().to_path_buf();
    let mut other = Session::open(other_dir, &origin);
    assert!(a.leader_ok());
    assert!(!other.leader_ok());
    other.note_edit("scratch", "Scratch\nlocal only");
    assert!(
        fs::read_to_string(a.dir().join("pages").join("scratch.txt"))
            .unwrap()
            .contains("local only")
    );
    let sent = other.sent_bodies().len();
    other.poll().unwrap();
    assert_eq!(other.sent_bodies().len(), sent);
    covered.push("windows");

    let old = scratch("v100");
    fs::create_dir_all(old.join("pages")).unwrap();
    fs::write(old.join("pages").join("welcome.txt"), "Welcome\nstill here").unwrap();
    fs::write(
        old.join("library.automerge"),
        omacus_doc::Library::new().save(),
    )
    .unwrap();
    let legacy = Session::open(old.clone(), &origin);
    assert!(legacy.sent_bodies().is_empty());
    assert_eq!(legacy.screen, Screen::Closed);
    assert!(!old.join("sync").join("device.bin").exists());
    assert!(
        fs::read_to_string(old.join("pages").join("welcome.txt"))
            .unwrap()
            .contains("still here")
    );
    covered.push("update");

    let mut fresh = Session::open(scratch("pass-set"), &origin);
    fresh.testing_without_keyring();
    fresh.begin_setup();
    assert_eq!(fresh.screen, Screen::PassSet);
    fresh.set_pass_fields("short", "short");
    assert_eq!(
        fresh.submit_pass().unwrap_err(),
        "Use at least 8 characters."
    );
    fresh.set_pass_fields("lantern-dock-42", "lantern-dock");
    assert_eq!(
        fresh.submit_pass().unwrap_err(),
        "Type the same passphrase again."
    );
    fresh.set_pass_fields("lantern-dock-42", "lantern-dock-42");
    fresh.submit_pass().unwrap();
    assert_eq!(fresh.screen, Screen::Choice);
    drop(fresh);

    let mut setup = Session::open(scratch("key-setup"), &origin);
    setup.testing_needs_key_setup();
    setup.begin_setup();
    assert_eq!(setup.screen, Screen::Keyring);
    assert!(!keys::has_pass_file(setup.dir()));
    setup.prepare_keyring().unwrap();
    assert_eq!(setup.screen, Screen::Choice);
    assert!(!keys::has_pass_file(setup.dir()));
    drop(setup);

    let mut alt = Session::open(scratch("key-pass"), &origin);
    alt.testing_needs_key_setup();
    alt.begin_setup();
    assert_eq!(alt.screen, Screen::Keyring);
    alt.choose_passphrase();
    assert_eq!(alt.screen, Screen::PassSet);
    assert!(!keys::has_pass_file(alt.dir()));
    drop(alt);

    let password = "lantern-dock-42";
    a.testing_rewrap_pass(password).unwrap();
    assert_eq!(keys::kind(a.dir()), Some("pass"));
    assert!(keys::is_private(a.dir()));
    let stored = fs::read(keys::path(a.dir())).unwrap();
    assert!(
        !stored
            .windows(b"OMACUS-DEVICE".len())
            .any(|window| window == b"OMACUS-DEVICE"),
        "the device key was stored in a plain file"
    );
    assert!(
        !stored
            .windows(password.len())
            .any(|window| window == password.as_bytes()),
        "the passphrase was written to disk"
    );
    let book = fs::read(a.dir().join("sync").join("book.json")).unwrap_or_default();
    assert!(
        !book
            .windows(password.len())
            .any(|window| window == password.as_bytes()),
        "the passphrase was written to the sync book"
    );
    let dir = a.dir().to_path_buf();
    let mut locked = Session::open(dir, &origin);
    assert_eq!(locked.screen, Screen::PassEnter);
    assert!(!locked.desk_open());
    locked.set_pass_fields("wrong-pass-99", "");
    assert_eq!(
        locked.submit_pass().unwrap_err(),
        "That passphrase didn't work. Try again."
    );
    locked.set_pass_fields(password, "");
    locked.submit_pass().unwrap();
    assert!(locked.desk_open());
    assert_eq!(locked.account_id(), a.account_id());

    a.ask_off();
    a.turn_off().unwrap();
    assert_eq!(a.screen, Screen::Closed);
    assert_eq!(a.chip(Instant::now()), Chip::Hidden);
    assert!(!keys::path(a.dir()).exists());
    assert!(a.page_text("trip").is_some());
    covered.push("off");

    covered.sort();
    covered.dedup();
    let mut expected = PARITY_ROWS.to_vec();
    expected.sort();
    assert_eq!(covered, expected, "missing parity rows");
}

fn library(pages: &[(&str, &str)]) -> (Vec<u8>, Vec<(String, String)>) {
    let mut lib = omacus_doc::Library::new();
    let mut owned = Vec::new();
    for (id, text) in pages {
        lib.reconcile(id, text, None);
        lib.note_written(id, text);
        owned.push(((*id).to_string(), (*text).to_string()));
    }
    (lib.save(), owned)
}

fn start_relay() -> (String, String) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let dir = std::env::temp_dir().join(format!("omacus-desk-relay-{port}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let mut store = omacus_relay::store::Store::open_dir(&dir);
    let secret = b"desktop-sync-test!";
    store.set_access_secret(secret);
    let code = omacus_relay::access::mint(secret, 4, b"desk01").unwrap();
    let store = std::sync::Arc::new(std::sync::Mutex::new(store));
    std::thread::spawn(move || {
        omacus_relay::http::serve(listener, dir.join("www"), dir.join("site"), store);
    });
    (format!("http://127.0.0.1:{port}"), code)
}

fn linked_pair(dir: &Path, origin: &str, code: &str) -> (Session, Session) {
    let mut desk = Session::open(dir.join("desk"), origin);
    desk.begin_setup();
    desk.choose_first();
    desk.set_access(code);
    desk.continue_access().unwrap();
    let words = desk.words_grid().unwrap().clone();
    desk.set_wrote(true);
    desk.go_check();
    for (i, n) in desk.asks().into_iter().enumerate() {
        desk.pick(i, &words[usize::from(n - 1)]);
    }
    let (doc, pages) = library(&[("trip", "Trip\ntrain 8"), ("map", "Map\nroute 3")]);
    desk.adopt(LocalPages {
        doc,
        pages,
        ..LocalPages::default()
    });
    desk.confirm().unwrap();
    desk.bring().unwrap();
    desk.start_invite().unwrap();
    let mut phone = Session::open(dir.join("phone"), origin);
    phone.submit_join(desk.invite_code()).unwrap();
    desk.poll_requests().unwrap();
    desk.open_approve();
    assert_eq!(desk.numbers(), phone.numbers());
    assert_eq!(desk.four_words(), phone.four_words());
    desk.approve().unwrap();
    phone.poll().unwrap();
    phone.accept_match().unwrap();
    desk.done();
    phone.done();
    for client in [&mut desk, &mut phone] {
        client.sync_now().unwrap();
        if client.is_dirty() {
            client.sync_now().unwrap();
        }
    }
    desk.sync_now().unwrap();
    (desk, phone)
}

#[test]
fn server_receipt_requires_an_exchange_in_this_session() {
    let dir = tempfile::tempdir().unwrap();
    let (origin, code) = start_relay();
    let (desk, _phone) = linked_pair(dir.path(), &origin, &code);
    assert!(desk.last_exchange().is_some());
    drop(desk);
    let mut desk = Session::open(dir.path().join("desk"), &origin);
    desk.set_socket_live(true);
    assert!(desk.last_exchange().is_none());
    desk.set_origin("http://127.0.0.1:0");
    assert!(desk.sync_now().is_err());
    assert!(desk.last_exchange().is_none());
    desk.set_origin(&origin);
    desk.sync_now().unwrap();
    let elapsed = desk.last_exchange().unwrap();
    desk.set_origin("http://127.0.0.1:0");
    assert!(desk.sync_now().is_err());
    assert!(desk.last_exchange().unwrap() >= elapsed);
    assert!(
        desk.display_shell(&super::session::Work::Poll)
            .last_exchange()
            .is_some()
    );
}

#[test]
fn a_restarted_reader_can_write_the_page_it_pulled() {
    let dir = tempfile::tempdir().unwrap();
    let (origin, code) = start_relay();
    let (mut desk, mut phone) = linked_pair(dir.path(), &origin, &code);
    phone.note_edit("trip", "Trip\ntrain 9");
    phone.sync_now().unwrap();
    desk.sync_now().unwrap();
    assert_eq!(desk.page_text("trip"), Some("Trip\ntrain 9"));
    drop(desk);
    let mut desk = Session::open(dir.path().join("desk"), &origin);
    desk.note_edit("trip", "Trip\ntrain 10");
    desk.sync_now().unwrap();
    phone.sync_now().unwrap();
    assert_eq!(phone.page_text("trip"), Some("Trip\ntrain 10"));
    desk.note_edit("trip", "Trip\ntrain 11");
    phone.note_edit("trip", "Trip\ntrain 12");
    phone.sync_now().unwrap();
    desk.sync_now().unwrap();
    let library = omacus_doc::Library::load(&desk.library_bytes()).unwrap();
    let choices = library.conflicts();
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].ours, "train 11");
    assert_eq!(choices[0].theirs, "train 12");
}

#[test]
fn a_failed_key_checkpoint_does_not_acknowledge_a_pull() {
    let dir = tempfile::tempdir().unwrap();
    let (origin, code) = start_relay();
    let (mut desk, mut phone) = linked_pair(dir.path(), &origin, &code);
    let book = dir.path().join("desk/sync/book.json");
    let before = fs::read(&book).unwrap();
    phone.note_edit("trip", "Trip\nboat 2");
    phone.sync_now().unwrap();
    desk.fail_next_key_write();
    assert!(desk.sync_now().is_err());
    assert_eq!(fs::read(&book).unwrap(), before);
    drop(desk);
    let mut desk = Session::open(dir.path().join("desk"), &origin);
    desk.sync_now().unwrap();
    assert_eq!(desk.page_text("trip"), Some("Trip\nboat 2"));
    desk.note_edit("trip", "Trip\nboat 3");
    desk.sync_now().unwrap();
    phone.sync_now().unwrap();
    assert_eq!(phone.page_text("trip"), Some("Trip\nboat 3"));
}

#[test]
fn quitting_after_approval_does_not_skip_a_failed_key_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    let (origin, code) = start_relay();
    let (mut desk, _phone) = linked_pair(dir.path(), &origin, &code);
    desk.start_invite().unwrap();
    let mut guest = Session::open(dir.path().join("guest"), &origin);
    guest.submit_join(desk.invite_code()).unwrap();
    desk.poll_requests().unwrap();
    desk.open_approve();
    desk.fail_next_key_write();
    assert!(desk.approve().is_err());
    assert!(desk.approval_waiting());
    drop(desk);
    let mut desk = Session::open(dir.path().join("desk"), &origin);
    assert!(desk.claim_retry_save());
    desk.run_work(super::session::Work::SaveKey);
    desk.sync_now().unwrap();
    assert_eq!(desk.devices().len(), 3);
    guest.poll().unwrap();
    guest.accept_match().unwrap();
    assert_eq!(guest.page_text("map"), Some("Map\nroute 3"));
}

#[test]
fn only_the_computer_showing_the_invite_can_approve_it() {
    let dir = tempfile::tempdir().unwrap();
    let (origin, code) = start_relay();
    let (mut desk, mut phone) = linked_pair(dir.path(), &origin, &code);
    phone.start_invite().unwrap();
    let mut guest = Session::open(dir.path().join("guest"), &origin);
    guest.submit_join(phone.invite_code()).unwrap();
    desk.poll_requests().unwrap();
    assert!(!desk.has_pending());
    phone.poll_requests().unwrap();
    assert!(phone.has_pending());
    phone.open_approve();
    assert_eq!(guest.numbers(), phone.numbers());
    assert_eq!(guest.four_words(), phone.four_words());
    phone.deny().unwrap();
    assert!(guest.poll().is_err());
    assert!(guest.page_text("trip").is_none());
}

#[test]
fn window_changes_survive_the_background_session_and_a_quit() {
    let dir = tempfile::tempdir().unwrap();
    let (origin, code) = start_relay();
    let (mut worker, mut phone) = linked_pair(dir.path(), &origin, &code);
    let mut window = worker.display_shell(&super::session::Work::Poll);
    window.set_in_set("scratch", false);
    window.delete_page("map");
    phone.note_edit("trip", "Trip\ntrain 9");
    phone.sync_now().unwrap();
    worker.sync_now().unwrap();
    window.resume(worker);
    assert_eq!(window.page_text("trip"), Some("Trip\ntrain 9"));
    window.note_edit("scratch", "Scratch\ntea 3");
    assert!(!window.in_set("scratch"));
    window.sync_now().unwrap();
    phone.sync_now().unwrap();
    assert_eq!(phone.page_text("map"), None);
    assert_eq!(phone.page_text("scratch"), None);
    let mut shell = window.display_shell(&super::session::Work::Poll);
    shell.set_in_set("local", false);
    fs::write(dir.path().join("desk/pages/local.txt"), "Local\nbus 5").unwrap();
    shell.restore_page("map", "Map\nroute 5");
    drop(shell);
    drop(window);
    let mut desk = Session::open(dir.path().join("desk"), &origin);
    assert!(desk.is_dirty());
    assert!(!desk.in_set("local"));
    desk.sync_now().unwrap();
    phone.sync_now().unwrap();
    assert_eq!(phone.page_text("map"), Some("Map\nroute 5"));
    assert_eq!(phone.page_text("local"), None);
    assert_eq!(desk.page_text("local"), Some("Local\nbus 5"));
}

#[test]
fn offline_edits_and_deletes_survive_relaunch_and_another_writer() {
    let dir = tempfile::tempdir().unwrap();
    let (origin, code) = start_relay();
    let (mut desk, mut phone) = linked_pair(dir.path(), &origin, &code);
    desk.set_origin("http://127.0.0.1:1");
    desk.note_edit("trip", "Trip\ntrain 8\nlunch 6");
    desk.delete_page("map");
    desk.set_in_set("scratch", false);
    desk.note_edit("scratch", "Scratch\ntea 3");
    assert!(desk.sync_now().unwrap_err().starts_with("Offline"));
    drop(desk);
    phone.note_edit("trip", "Trip\ntrain 8\nsnack 2");
    phone.sync_now().unwrap();
    let mut desk = Session::open(dir.path().join("desk"), &origin);
    assert!(desk.is_dirty());
    assert!(!desk.in_set("scratch"));
    desk.sync_now().unwrap();
    phone.sync_now().unwrap();
    let text = phone.page_text("trip").unwrap();
    assert!(
        text.contains("lunch 6") && text.contains("snack 2"),
        "{text}"
    );
    assert_eq!(desk.page_text("trip"), Some(text));
    assert_eq!(phone.page_text("scratch"), None);
    assert_eq!(desk.page_text("scratch"), Some("Scratch\ntea 3"));
    assert_eq!(desk.page_text("map"), None);
    assert_eq!(phone.page_text("map"), None);
    assert!(!dir.path().join("desk/sync/outbox.bin").exists());
    desk.restore_page("map", "Map\nroute 4");
    drop(desk);
    phone.note_edit("trip", &format!("{text}\ntaxi 7"));
    phone.sync_now().unwrap();
    let mut desk = Session::open(dir.path().join("desk"), &origin);
    desk.sync_now().unwrap();
    phone.sync_now().unwrap();
    assert_eq!(phone.page_text("map"), Some("Map\nroute 4"));
}

#[test]
fn a_half_finished_sync_offers_setup_and_keeps_pages() {
    let dir = scratch("half");
    fs::create_dir_all(dir.join("sync")).unwrap();
    fs::create_dir_all(dir.join("pages")).unwrap();
    fs::write(
        dir.join("sync").join("book.json"),
        r#"{"account":"abc","revision":2,"member":true,"removed":true}"#,
    )
    .unwrap();
    fs::write(dir.join("pages").join("pantry.txt"), "Pantry\noats\n").unwrap();
    let session = Session::open(dir.clone(), "http://127.0.0.1:9");
    assert!(session.offer_setup());
    assert!(!session.paused());
    assert_eq!(
        fs::read_to_string(dir.join("pages").join("pantry.txt")).unwrap(),
        "Pantry\noats\n"
    );
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "omacus-desk-{name}-{}-{}",
        std::process::id(),
        name.len()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn copy_dir(from: &Path, to: &Path) -> PathBuf {
    let _ = fs::remove_dir_all(to);
    copy_tree(from, to);
    to.to_path_buf()
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &dest);
        } else {
            fs::copy(entry.path(), dest).unwrap();
        }
    }
}

fn assert_rule(session: &Session, words: &[String; 12]) {
    let sent = session.sent_bodies().join("\n");
    for needle in [
        "ferry = 40",
        "milk $3",
        "pier 12",
        "dock fee 18",
        "offline marker 7",
        "OMACUS-DEVICE",
        "alpha berth",
        "beta berth",
    ] {
        assert!(!sent.contains(needle), "{needle} left this computer");
    }
    for body in session.sent_bodies() {
        if let Some(found) = word_leak(body, words) {
            panic!("a recovery word left this computer: {found}");
        }
    }
    let book = fs::read_to_string(session.dir().join("sync").join("book.json")).unwrap_or_default();
    assert!(!book.contains("OMACUS-DEVICE"));
    assert!(!book.contains("pier 12"));
    assert!(!book.contains("ferry = 40"));
    if let Some(found) = word_leak(&book, words) {
        panic!("a recovery word was written into the sync book: {found}");
    }
    if let Some(kind) = keys::kind(session.dir()) {
        let bytes = fs::read(keys::path(session.dir())).unwrap_or_default();
        assert_ne!(kind, "file", "the device key was stored in a plain file");
        assert!(keys::is_private(session.dir()));
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("OMACUS-DEVICE"));
    }
    walk_clean(session.dir(), words);
}

fn walk_clean(dir: &Path, words: &[String; 12]) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_clean(&path, words);
            continue;
        }
        if path.file_name().and_then(|n| n.to_str()) == Some("device.bin") {
            continue;
        }
        if path.extension().and_then(|ext| ext.to_str()) == Some("txt") {
            let text = fs::read_to_string(&path).unwrap_or_default();
            assert!(!text.contains("OMACUS-DEVICE"));
            // A page can say "this computer". That is the title, not the phrase.
            let phrase = words.join(" ");
            assert!(
                !text.contains(&phrase),
                "{} has the recovery phrase",
                path.display()
            );
            continue;
        }
        let bytes = fs::read(&path).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("OMACUS-DEVICE"), "{}", path.display());
        // Sealed bytes and automerge files are binary. A word can show up in
        // that noise, or as a field name such as "account", without being sent.
        if bytes.contains(&0) || path.extension().and_then(|ext| ext.to_str()) == Some("bin") {
            continue;
        }
        if let Some(found) = word_leak(&text, words) {
            panic!("{} contains a recovery word: {found}", path.display());
        }
    }
}

/// The phrase, and each word where a person could read it.
///
/// Field names are ordinary protocol words (`account`, `state`). A sealed
/// record is base64 of ciphertext plus a few protocol bytes, including the
/// signer id `recovery-signer`. That blob is not text: a word inside it is
/// the id or the cipher, not the phrase. Short base64 that decodes to
/// readable text is still checked, and the whole phrase is checked in every
/// decoded field.
fn word_leak(raw: &str, words: &[String; 12]) -> Option<String> {
    let phrase = words.join(" ");
    if !phrase.is_empty() && raw.contains(&phrase) {
        return Some(phrase);
    }
    let mut readable = String::new();
    let mut blobs = Vec::new();
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(value) => collect_readable(&value, &mut readable, &mut blobs),
        Err(_) => collect_runs(raw, &mut readable, &mut blobs),
    };
    if !phrase.is_empty()
        && (readable.contains(&phrase)
            || blobs
                .iter()
                .any(|blob| contains_bytes(blob, phrase.as_bytes())))
    {
        return Some(phrase);
    }
    words
        .iter()
        .find(|word| readable.contains(word.as_str()))
        .cloned()
}

fn collect_readable(value: &serde_json::Value, out: &mut String, blobs: &mut Vec<Vec<u8>>) {
    match value {
        serde_json::Value::String(text) => append_readable(text, out, blobs),
        serde_json::Value::Array(items) => {
            for item in items {
                collect_readable(item, out, blobs);
            }
        }
        serde_json::Value::Object(map) => {
            for item in map.values() {
                collect_readable(item, out, blobs);
            }
        }
        _ => {}
    }
}

fn append_readable(text: &str, out: &mut String, blobs: &mut Vec<Vec<u8>>) {
    match opaque(text) {
        Some(Opaque::Hex) => {}
        Some(Opaque::Base64) => {
            let Some(bytes) = decode_base64(text) else {
                return;
            };
            if let Ok(clear) = std::str::from_utf8(&bytes)
                && !clear.is_empty()
                && clear
                    .chars()
                    .all(|c| c.is_ascii_graphic() || c.is_ascii_whitespace())
            {
                out.push('\n');
                out.push_str(clear);
            } else {
                blobs.push(bytes);
            }
        }
        None => {
            out.push('\n');
            out.push_str(text);
        }
    }
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

enum Opaque {
    Hex,
    Base64,
}

fn opaque(text: &str) -> Option<Opaque> {
    if text.len() >= 16
        && text.len().is_multiple_of(2)
        && text.chars().all(|c| c.is_ascii_hexdigit())
    {
        return Some(Opaque::Hex);
    }
    // Eight characters is the encoding of a short word. Longer sealed fields
    // use the same alphabet, with a digit or a capital so a plain word stays.
    if text.len() < 8 {
        return None;
    }
    let base64 = text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '-' | '_'));
    if base64 && text.chars().any(|c| !c.is_ascii_lowercase()) {
        Some(Opaque::Base64)
    } else {
        None
    }
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let engines = [
        base64::engine::general_purpose::STANDARD,
        base64::engine::general_purpose::STANDARD_NO_PAD,
        base64::engine::general_purpose::URL_SAFE,
        base64::engine::general_purpose::URL_SAFE_NO_PAD,
    ];
    engines
        .into_iter()
        .find_map(|engine| engine.decode(text).ok())
}

fn collect_runs(text: &str, out: &mut String, blobs: &mut Vec<Vec<u8>>) {
    let mut run = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '-' | '_') {
            run.push(c);
        } else {
            flush_run(&mut run, out, blobs);
            out.push(c);
        }
    }
    flush_run(&mut run, out, blobs);
}

fn flush_run(run: &mut String, out: &mut String, blobs: &mut Vec<Vec<u8>>) {
    if !run.is_empty() {
        append_readable(run, out, blobs);
        run.clear();
    }
}

#[test]
fn a_field_name_is_not_a_recovery_word_leaving() {
    let mut words: [String; 12] = std::array::from_fn(|n| format!("madeup{n}"));
    words[0] = "account".into();
    words[1] = "state".into();
    words[2] = "secret".into();
    let body =
        r#"{"account":"0123456789abcdef0123456789abcdef","state":"pending","name":"Harbor desk"}"#;
    assert!(word_leak(body, &words).is_none());
    let leaked = r#"{"name":"account"}"#;
    assert_eq!(word_leak(leaked, &words).as_deref(), Some("account"));
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode("secret");
    let packed = format!(r#"{{"note":"{encoded}"}}"#);
    assert_eq!(word_leak(&packed, &words).as_deref(), Some("secret"));
    let phrase = words.join(" ");
    let pasted = format!(r#"{{"note":"{phrase}"}}"#);
    assert!(word_leak(&pasted, &words).is_some());
    words[3] = "recovery".into();
    let mut sealed = b"OMACUS-SYNC/2\npersonal".to_vec();
    sealed.extend_from_slice(b"recovery-signer\0");
    sealed.extend_from_slice(&[0xff, 0x01, 0x10]);
    let encoded = base64::engine::general_purpose::STANDARD.encode(&sealed);
    let record = format!(r#"{{"record":"{encoded}"}}"#);
    assert!(
        word_leak(&record, &words).is_none(),
        "the signer id is not the recovery phrase"
    );
    let phrase = words.join(" ");
    let mut hidden = phrase.as_bytes().to_vec();
    hidden.push(0);
    let packed = base64::engine::general_purpose::STANDARD.encode(&hidden);
    let leaked = format!(r#"{{"record":"{packed}"}}"#);
    assert_eq!(word_leak(&leaked, &words).as_deref(), Some(phrase.as_str()));
    words[4] = "harbor".into();
    let member = r#"{"membership":[{"id":"harbor"}]}"#;
    assert_eq!(word_leak(member, &words).as_deref(), Some("harbor"));
}
