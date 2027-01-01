//! Sync for this window.
//!
//! Plain files stay the working copy. A sealed record is what leaves. The
//! server never receives the vault key, the device keys, the recovery words,
//! or the page text.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeroize::Zeroize;

use omacus_engine::sync_keys::{DeviceLabel, PageMember, PageSet, SyncMeta, Tombstone};
use omacus_engine::sync_objects::{Incoming, Outgoing, Slot};
use omacus_sync_web::desk::{self, Desk};
use omacus_sync_web::invite;

use super::keys;
use super::qr;
use super::wire::{self, Client};
use crate::sheets::write_atomic;

pub const CLIPBOARD_SECS: u64 = 60;
/// How long the server keeps an invite code.
pub const INVITE_SECS: u64 = 5 * 60;
pub const CLIPBOARD_NOTE: &str =
    "Clipboard history may keep these words. Writing them down is safest.";
pub const PARTIAL_NOTE: &str = "Recovery may be incomplete. Changes after a device was removed may be missing. Open Omacus on a linked device that still has your pages, then try Sync now.";

pub const PARITY_ROWS: &[&str] = &[
    "explainer",
    "choice",
    "start",
    "words",
    "check",
    "ready",
    "join",
    "scan",
    "approve",
    "waiting",
    "devices",
    "off",
    "recover",
    "chip",
    "merge",
    "pages-here",
    "clash",
    "locked",
    "folders",
    "trash",
    "export",
    "offline",
    "set",
    "invite-only",
    "windows",
    "update",
];

pub const INTRO: &[&str] = &[
    "Pages are encrypted on this computer. The server cannot read them.",
    "Choose which pages to include. Your pages stay as files on this computer.",
    "Start a new set and save 12 recovery words. Invite required.",
    "Use a code to link another phone or computer.",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Closed,
    Intro,
    Choice,
    Start,
    Words,
    PrintWords,
    Check,
    Ready,
    Home,
    Invite,
    Join,
    Scan,
    Waiting,
    Match,
    Approve,
    Recover,
    OffAsk,
    OffFailed,
    RemoveAsk,
    Removed,
    PagesHere,
    Locked,
    Clash,
    Rename,
    RenameVault,
    PassSet,
    PassEnter,
    Keyring,
    /// Sync was on here, and the saved key did not open this time.
    KeyUnread,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    Hidden,
    Live,
    Syncing,
    Offline,
    Paused,
    NotSaved,
    Waiting,
    ListChanged,
}

/// Six hex characters. The same set of pages produces the same code on every device.
pub fn set_fingerprint(account: &str) -> String {
    if account.is_empty() {
        return String::new();
    }
    let mut hash: u32 = 2_166_136_261;
    for byte in account.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    format!("{hash:08x}")[..6].to_string()
}

impl Chip {
    pub fn label(self) -> Option<&'static str> {
        match self {
            Chip::Hidden => None,
            Chip::Live => Some("Live"),
            Chip::Syncing => Some("Syncing"),
            Chip::Offline => Some("Offline"),
            Chip::Paused => Some("Sync paused"),
            Chip::NotSaved => Some("Not saved"),
            Chip::Waiting => Some("Device waiting"),
            Chip::ListChanged => Some("List changed"),
        }
    }
}

#[cfg(test)]
mod fingerprint_tests {
    use super::set_fingerprint;

    #[test]
    fn the_set_code_matches_the_web_app() {
        assert_eq!(set_fingerprint("harbor-set"), "71f1e7");
        assert!(set_fingerprint("").is_empty());
        let mark = set_fingerprint(&"ab".repeat(32));
        assert_eq!(mark.len(), 6);
        assert!(mark.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(&mark, &"ab".repeat(3));
    }
}

/// Shown when the linked phones and computers are not the list last acknowledged.
pub const LIST_NOTE: &str = "The list of phones and computers changed. One that was removed can still read pages it already saved. New pages stay with the ones still linked. Your recovery words can put the list back.";

/// The relay uses one sentence for a missing mailbox and for a device it will
/// not authenticate. That is not proof this computer was removed.
pub const COPY_UNREADABLE: &str = "That copy could not be read.";

/// What a person sees when the saved copy could not be read. Sync stays on.
pub const COPY_MISSED: &str =
    "This computer could not read the saved copy. Your pages are still here.";

/// Hover and the paused screen. This computer is actually off the list.
pub const PAUSED_HINT: &str =
    "This computer is not on the list. New pages stay here. Open Sync to join again.";

/// The approval dialog, when the red sentence is about the saved copy.
pub const COPY_NOTE: &str = "That sentence is about the saved copy, not this request. The numbers and the words are still the ones on that phone. Yes adds it only if this computer can save the list.";

/// The approval dialog, when the request itself has no numbers or words.
pub const REQUEST_UNREADABLE: &str = "This request could not be read, so it is not added.";

/// The first list is the baseline. The same ids, in any order, are quiet.
pub fn list_ids_changed(previous: &[String], next: &[String]) -> bool {
    if previous.is_empty() {
        return false;
    }
    let mut before = previous.to_vec();
    let mut after = next.to_vec();
    tidy_ids(&mut before);
    tidy_ids(&mut after);
    before != after
}

fn tidy_ids(ids: &mut Vec<String>) {
    ids.retain(|id| !id.is_empty());
    ids.sort();
    ids.dedup();
}

#[derive(Clone, Debug)]
pub struct Clash {
    pub title: String,
    pub local_id: String,
}

#[derive(Clone, Debug, Default)]
pub struct LocalPages {
    pub doc: Vec<u8>,
    pub pages: Vec<(String, String)>,
    pub locked: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct DeviceRow {
    pub id: String,
    pub name: String,
    pub here: bool,
    /// When that device last opened these pages, in seconds since 1970.
    pub seen: Option<u64>,
}

/// How often a device says it was opened. Often enough to tell a device in
/// use from one in a drawer, and rare enough that it is not a save a minute.
pub const OPENED_EVERY_SECS: u64 = 10 * 60;

/// "Opened today", for the device list. `now` and `seen` are seconds since 1970.
pub fn opened_label(now: u64, seen: u64) -> String {
    let days = now.saturating_sub(seen) / 86_400;
    match days {
        0 => "Opened today".to_string(),
        1 => "Opened yesterday".to_string(),
        2..=29 => format!("Opened {days} days ago"),
        _ => "Opened over a month ago".to_string(),
    }
}

pub struct PrintJob {
    #[cfg_attr(not(test), allow(dead_code))]
    pub path: Option<PathBuf>,
}

/// A sync step that talks to the key store or the relay. The window queues it
/// and runs it off the thread that draws.
#[derive(Clone, Debug)]
pub enum Work {
    LoadKey,
    BeginSetup,
    PrepareKeyring,
    ContinueAccess,
    Confirm,
    Bring,
    LeaveFiles,
    KeepBoth,
    LeaveClash,
    StartInvite,
    SubmitJoin,
    AcceptMatch,
    Approve,
    Deny,
    Recover,
    TurnOff,
    RemoveDevice(String),
    CheckAgain,
    SubmitPass,
    SaveRename(String),
    ConfirmMove,
    SaveKey,
    Poll,
    SyncNow,
}

impl Work {
    fn label(&self) -> &'static str {
        match self {
            Work::LoadKey => "Opening the sync key…",
            Work::BeginSetup | Work::SubmitPass => "Checking the key store…",
            Work::PrepareKeyring => "Setting up the key store…",
            Work::ContinueAccess => "Checking your invite…",
            Work::StartInvite => "Creating a one-time code…",
            Work::SubmitJoin => "Asking to join…",
            Work::Recover => "Opening your encrypted pages…",
            Work::TurnOff => "Leaving the device list…",
            Work::RemoveDevice(_) => "Updating the device list…",
            Work::Approve => "Approving this device…",
            Work::SaveKey | Work::AcceptMatch | Work::Confirm | Work::Bring | Work::LeaveFiles => {
                "Saving the sync key…"
            }
            Work::Poll => "",
            Work::SyncNow => "Syncing…",
            _ => "Saving…",
        }
    }

    fn quiet(&self) -> bool {
        matches!(self, Work::Poll)
    }
}

#[derive(Serialize, Deserialize)]
enum WindowChange {
    Destination(String, bool),
    Delete(String),
    Restore(String),
}

pub struct Session {
    dir: PathBuf,
    origin: String,
    page_origin: String,
    client: Client,
    desk: Option<Desk>,
    pub screen: Screen,
    words: Option<[String; 12]>,
    wrote: bool,
    pages_choice_from: Option<Screen>,
    setup_route: Option<Screen>,
    asks: [u8; 3],
    picks: [Option<String>; 3],
    choices: Vec<Vec<String>>,
    pub self_name: String,
    self_rev: u64,
    vault_name: String,
    name_rev: u64,
    access: String,
    join_code: String,
    join_id: String,
    join_proof: String,
    phrase: String,
    account: String,
    revision: u64,
    slots: Vec<Slot>,
    membership: Vec<PageMember>,
    tombstones: Vec<omacus_engine::sync_keys::Tombstone>,
    restoring: Vec<String>,
    /// Signed deletes waiting for a yes. More than two pages.
    removal_ask: Vec<omacus_engine::sync_keys::Tombstone>,
    /// A no on this set. The same deletes do not ask again, and the pages stay.
    removal_declined: Vec<omacus_engine::sync_keys::Tombstone>,
    doc: Vec<u8>,
    pages: Vec<(String, String)>,
    locked: Vec<String>,
    bases: Vec<(String, String)>,
    pub error: String,
    pending_device: Vec<u8>,
    pending_id: String,
    pending_name: String,
    invite_code: String,
    invite_link: String,
    /// When the code on screen was made. The server keeps it for five minutes.
    invite_at: Option<Instant>,
    on: bool,
    member: bool,
    removed: bool,
    dirty: bool,
    offline: bool,
    last_exchange: Option<Instant>,
    busy: bool,
    saving_since: Option<Instant>,
    leader: Option<File>,
    pub notice: String,
    seen: Vec<String>,
    list_note: bool,
    list_line: String,
    display_devices: Vec<DeviceRow>,
    /// Screenshot approve card. A real request still has to be readable.
    preview_readable: bool,
    /// Screenshot stand-in for a code or four words. Never a real secret.
    preview_masked: bool,
    clash: Option<Clash>,
    rename_id: String,
    rename_text: String,
    labels: Vec<BookDevice>,
    move_ask: Option<MoveAsk>,
    announced: Option<MoveAsk>,
    lock_settled: bool,
    pub covered: Vec<&'static str>,
    pass_buf: String,
    pass_again: String,
    pass_lock: Option<keys::PassLock>,
    pass_locked: bool,
    without_keyring: bool,
    pending: Option<Work>,
    window_changes: Vec<WindowChange>,
    frozen: bool,
    progress: String,
    defer_load: bool,
    /// A saved key that did not open. Sync stays on in the book, and Sync
    /// offers to try again instead of setting up.
    key_unread: bool,
    retry_save: bool,
    approval_sent: bool,
    key_note: String,
    live: super::live::Live,
    /// Sidebar, trash, and settings from the last pull. The window applies it once.
    pending_present: Option<String>,
    /// This run has already said when the pages were opened.
    opened_noted: bool,
    #[cfg(test)]
    fail_key_write: bool,
    #[cfg(test)]
    needs_key_setup: bool,
}

#[derive(Clone, Debug)]
pub struct MoveAsk {
    pub id: String,
    pub title: String,
    pub inside: bool,
}

impl Session {
    pub fn open(dir: PathBuf, origin: &str) -> Self {
        let mut session = Self::blank(dir, origin);
        if keys::has_pass_file(&session.dir) {
            session.pass_locked = true;
            session.screen = Screen::PassEnter;
        } else if keys::defer_secret_load(&session.dir) {
            // The key store is opened on the first background step, not while
            // the window is being created.
            session.defer_load = true;
        } else if let Some(plain) = keys::load(&session.dir).ok().flatten()
            && let Some((device, slots)) = split_blob(&plain)
            && let Ok(desk) = Desk::import_local(&device)
        {
            session.account = desk.account_hex().unwrap_or_default();
            session.desk = Some(desk);
            session.slots = slots;
            session.on = true;
            session.member = true;
            session.leader = lock_leader(&session.dir);
        }
        session.load_book();
        session.load_disk();
        session.restore_pending();
        session.restore_false_pause();
        session.tidy_half_state();
        if session.desk.is_none() && !session.defer_load && session.approval_sent {
            session.approval_sent = false;
            session.save_book();
        } else if !session.defer_load
            && session.approval_sent
            && session.desk.is_some()
            && !session.pass_locked
        {
            session.retry_save = true;
        }
        session
    }

    fn blank(dir: PathBuf, origin: &str) -> Self {
        let origin = origin.trim_end_matches('/').to_string();
        Self {
            client: Client::new(&origin),
            dir,
            origin,
            page_origin: "https://app.omacus.com".to_string(),
            desk: None,
            screen: Screen::Closed,
            words: None,
            wrote: false,
            pages_choice_from: None,
            setup_route: None,
            asks: [0; 3],
            picks: [None, None, None],
            choices: Vec::new(),
            self_name: guess_name(),
            self_rev: 1,
            vault_name: "My pages".to_string(),
            name_rev: 1,
            access: String::new(),
            join_code: String::new(),
            join_id: String::new(),
            join_proof: String::new(),
            phrase: String::new(),
            account: String::new(),
            revision: 0,
            slots: Vec::new(),
            membership: Vec::new(),
            tombstones: Vec::new(),
            restoring: Vec::new(),
            removal_ask: Vec::new(),
            removal_declined: Vec::new(),
            doc: Vec::new(),
            pages: Vec::new(),
            locked: Vec::new(),
            bases: Vec::new(),
            error: String::new(),
            pending_device: Vec::new(),
            pending_id: String::new(),
            pending_name: String::new(),
            invite_code: String::new(),
            invite_link: String::new(),
            invite_at: None,
            on: false,
            member: false,
            removed: false,
            dirty: false,
            offline: false,
            last_exchange: None,
            busy: false,
            saving_since: None,
            leader: None,
            notice: String::new(),
            seen: Vec::new(),
            list_note: false,
            list_line: String::new(),
            display_devices: Vec::new(),
            preview_readable: false,
            preview_masked: false,
            clash: None,
            rename_id: String::new(),
            rename_text: String::new(),
            labels: Vec::new(),
            move_ask: None,
            announced: None,
            lock_settled: false,
            covered: Vec::new(),
            pass_buf: String::new(),
            pass_again: String::new(),
            pass_lock: None,
            pass_locked: false,
            without_keyring: false,
            pending: None,
            window_changes: Vec::new(),
            frozen: false,
            progress: String::new(),
            defer_load: false,
            key_unread: false,
            retry_save: false,
            approval_sent: false,
            key_note: String::new(),
            live: super::live::Live::new(),
            pending_present: None,
            opened_noted: false,
            #[cfg(test)]
            fail_key_write: false,
            #[cfg(test)]
            needs_key_setup: false,
        }
    }

    pub fn ask(&mut self, work: Work) {
        if self.frozen || self.pending.is_some() {
            return;
        }
        self.pending = Some(work);
    }

    pub fn take_pending(&mut self) -> Option<Work> {
        self.pending.take()
    }

    pub fn frozen(&self) -> bool {
        self.frozen
    }

    fn restore_pending(&mut self) {
        if !self.member || self.removed || !self.leader_ok() {
            return;
        }
        if let Ok(bytes) = fs::read(self.dir.join("sync/window.json"))
            && let Ok((account, changes)) =
                serde_json::from_slice::<(String, Vec<WindowChange>)>(&bytes)
            && account == self.account
        {
            self.apply_window_changes(changes);
        }
        self.dirty = self.dirty_vs_base() || self.dir.join("sync/outbox.bin").is_file();
    }

    fn defer_change(&mut self, change: WindowChange) {
        if let WindowChange::Delete(id) | WindowChange::Restore(id) = &change {
            self.window_changes.retain(|prior| {
                !matches!(prior, WindowChange::Delete(page) | WindowChange::Restore(page) if page == id)
            });
        }
        self.window_changes.push(change);
        let bytes = serde_json::to_vec(&(&self.account, &self.window_changes)).unwrap();
        if write_atomic(&self.dir.join("sync/window.json"), &bytes).is_err() {
            self.error = "Could not save this change on this computer.".into();
        }
    }

    fn apply_window_changes(&mut self, changes: Vec<WindowChange>) {
        if changes.is_empty() {
            return;
        }
        for change in changes {
            match change {
                WindowChange::Destination(id, inside) => self.set_member_flag(&id, inside),
                WindowChange::Delete(id) => self.delete_page(&id),
                WindowChange::Restore(id) => {
                    if let Ok(text) =
                        fs::read_to_string(self.dir.join("pages").join(format!("{id}.txt")))
                    {
                        self.restore_page(&id, &text);
                    }
                }
            }
        }
        self.dirty = true;
        if self.save_book() {
            let _ = fs::remove_file(self.dir.join("sync/window.json"));
        }
    }

    pub fn resume(&mut self, mut worker: Session) {
        if self.progress.is_empty()
            && self.screen == Screen::Join
            && matches!(worker.screen, Screen::Waiting | Screen::Match)
        {
            worker.choose_join();
        }
        if self.progress.is_empty()
            && matches!(self.screen, Screen::Rename | Screen::RenameVault)
            && self.screen == worker.screen
        {
            worker.rename_text = std::mem::take(&mut self.rename_text);
        }
        if worker.account == self.account && worker.member {
            worker.apply_window_changes(std::mem::take(&mut self.window_changes));
        }
        *self = worker;
    }

    pub fn progress(&self) -> &str {
        &self.progress
    }

    pub fn key_note(&self) -> &str {
        &self.key_note
    }

    pub fn needs_key_save(&self) -> bool {
        self.approval_sent
    }

    /// True once, when the window should open the key store in the background.
    pub fn claim_deferred_load(&mut self) -> bool {
        if self.defer_load && !self.frozen {
            self.defer_load = false;
            return true;
        }
        false
    }

    /// True once, when an approval was sent and the key still needs writing.
    pub fn claim_retry_save(&mut self) -> bool {
        if self.retry_save && !self.frozen {
            self.retry_save = false;
            return true;
        }
        false
    }

    /// A copy the window can paint while the real session is on a background step.
    pub fn display_shell(&self, work: &Work) -> Self {
        let mut shell = Self::blank(self.dir.clone(), &self.origin);
        shell.pages_choice_from = self.pages_choice_from;
        shell.screen = self.screen;
        shell.on = self.on;
        shell.member = self.member;
        shell.removed = self.removed;
        shell.error = self.error.clone();
        shell.pass_locked = self.pass_locked;
        shell.offline = self.offline;
        shell.last_exchange = self.last_exchange;
        if work.quiet() && self.screen != Screen::Closed {
            shell.display_devices = self.devices();
            shell.rename_id.clone_from(&self.rename_id);
            shell.rename_text.clone_from(&self.rename_text);
            shell.list_note = self.list_note;
            if self.list_note {
                shell.list_line = self.list_change_sentence_now();
            }
            shell.clash.clone_from(&self.clash);
        }
        shell.account = self.account.clone();
        shell.join_code = self.join_code.clone();
        // The invite screen stays up while a poll runs. Without the code the
        // card blinked to an empty one on every poll.
        shell.invite_code = self.invite_code.clone();
        shell.invite_link = self.invite_link.clone();
        shell.invite_at = self.invite_at;
        shell.pending_device = self.pending_device.clone();
        shell.pending_id = self.pending_id.clone();
        shell.pending_name = self.pending_name.clone();
        shell.vault_name = self.vault_name.clone();
        // Navigation must keep the same vault assignment while the worker owns
        // the live session, including pages held locally by a lock.
        shell.membership = self.membership.clone();
        shell.locked = self.locked.clone();
        shell.self_name = self.self_name.clone();
        shell.notice = self.notice.clone();
        shell.key_note = self.key_note.clone();
        shell.approval_sent = self.approval_sent;
        shell.live = self.live.clone();
        shell.revision = self.revision;
        shell.dirty = self.dirty;
        shell.frozen = true;
        shell.progress = work.label().to_string();
        if !work.quiet() && shell.screen == Screen::Closed {
            shell.screen = Screen::Intro;
        }
        if work.quiet() {
            shell.busy = false;
            shell.saving_since = None;
        } else {
            shell.busy = true;
            shell.saving_since = Some(Instant::now() - Duration::from_secs(2));
        }
        shell
    }

    pub fn run_work(&mut self, work: Work) {
        self.progress = work.label().to_string();
        if !work.quiet() {
            self.busy = true;
            self.saving_since = Some(Instant::now());
        }
        let result = match work {
            Work::LoadKey => {
                self.load_deferred_key();
                Ok(())
            }
            Work::BeginSetup => {
                self.begin_setup();
                Ok(())
            }
            Work::PrepareKeyring => self.prepare_keyring(),
            Work::ContinueAccess => self.continue_access(),
            Work::Confirm => self.confirm(),
            Work::Bring => self.bring(),
            Work::LeaveFiles => self.leave_files(),
            Work::KeepBoth => self.keep_both(),
            Work::LeaveClash => self.leave_clash(),
            Work::StartInvite => self.start_invite(),
            Work::SubmitJoin => {
                let code = self.join_code.clone();
                self.submit_join(&code)
            }
            Work::AcceptMatch => self.accept_match(),
            Work::Approve => self.approve(),
            Work::Deny => self.deny(),
            Work::Recover => self.recover(),
            Work::TurnOff => self.turn_off(),
            Work::RemoveDevice(id) => self.remove_device(&id),
            Work::CheckAgain => self.check_again(),
            Work::SubmitPass => self.submit_pass(),
            Work::SaveRename(name) => self.save_rename(&name),
            Work::ConfirmMove => self.confirm_move(),
            Work::SaveKey => self.retry_key_write(),
            Work::Poll => self.poll(),
            Work::SyncNow => self.sync_now(),
        };
        if self.screen == Screen::Choice
            && let Some(route) = self.setup_route.take()
        {
            match route {
                Screen::Start => self.choose_first(),
                Screen::Join => self.choose_join(),
                Screen::Recover => self.choose_recover(),
                _ => {}
            }
        }
        if let Err(error) = result
            && error != "Enter a passphrase."
            && !keys::wants_key_setup(&error)
            && self.error.is_empty()
        {
            self.error = error;
        }
        self.progress.clear();
        self.busy = false;
        self.saving_since = None;
        self.frozen = false;
    }

    pub fn job_lost(&mut self) {
        self.frozen = false;
        self.busy = false;
        self.saving_since = None;
        if self.error.is_empty() {
            self.error = "Sync stopped. Try again.".into();
        }
    }

    fn load_deferred_key(&mut self) {
        self.defer_load = false;
        match keys::load(&self.dir) {
            Ok(Some(plain)) => {
                if let Err(error) = self.install_device(plain) {
                    self.key_unread = true;
                    self.screen = Screen::KeyUnread;
                    self.error = error;
                    return;
                }
                self.key_unread = false;
                // An older build kept the whole record in the keyring, where
                // a long one was cut short. Write it the current way.
                if keys::stored_in_keyring_whole(&self.dir) {
                    let _ = self.save_secret();
                }
                self.restore_false_pause();
                if self.approval_sent && !self.pass_locked {
                    let _ = self.retry_key_write();
                }
            }
            Ok(None) => self.tidy_half_state(),
            Err(error) => {
                if keys::wants_key_setup(&error) {
                    self.screen = Screen::Keyring;
                    self.error.clear();
                } else if error == "The key store took too long." {
                    self.screen = Screen::Keyring;
                    self.error = "The key store took too long. Try again.".into();
                } else {
                    self.key_unread = true;
                    self.error = error;
                    self.screen = Screen::KeyUnread;
                }
            }
        }
    }

    fn retry_key_write(&mut self) -> Result<(), String> {
        self.save_secret()?;
        self.approval_sent = false;
        self.pending_id.clear();
        self.pending_device.clear();
        self.save_book();
        if self.on {
            self.screen = Screen::Home;
        }
        Ok(())
    }

    /// An earlier attempt wrote sync flags and never stored a key. The pages stay.
    fn tidy_half_state(&mut self) {
        if self.desk.is_some() || self.pass_locked || self.defer_load {
            return;
        }
        if !(self.on || self.member || self.removed) {
            return;
        }
        self.on = false;
        self.member = false;
        self.removed = false;
        self.save_book();
    }

    fn demo_devices() -> Vec<DeviceRow> {
        vec![
            DeviceRow {
                id: "desk".into(),
                name: "Harbor desk".into(),
                here: true,
                seen: None,
            },
            DeviceRow {
                id: "phone".into(),
                name: "Harbor phone".into(),
                here: false,
                // Three days back from whenever the picture is taken.
                seen: Some(now_secs().saturating_sub(3 * 86_400)),
            },
        ]
    }

    pub fn preview(&mut self, kind: &str) {
        if self.pages.is_empty() && std::env::var_os("OMACUS_SYNC_CARD").is_none() {
            self.pages = vec![
                (
                    "trip".into(),
                    "Trip Budget\nFlights $640\nHotel, 4 nights $820".into(),
                ),
                ("groceries".into(), "Groceries\nmilk 3".into()),
            ];
        }
        self.vault_name = "My pages".into();
        self.self_name = "Harbor desk".into();
        match kind {
            "explainer" | "intro" => self.screen = Screen::Intro,
            "pages" => self.screen = Screen::PagesHere,
            "locked" => {
                if self.locked.is_empty() {
                    self.locked = vec!["harbor".into()];
                }
                self.screen = Screen::Locked;
            }
            "clash" => {
                self.clash = Some(Clash {
                    title: "Trip Budget".into(),
                    local_id: "trip".into(),
                });
                self.screen = Screen::Clash;
            }
            "waiting" => {
                if !self.pages.iter().any(|(id, _)| id == "scratch") {
                    self.pages.push(("scratch".into(), "Scratch\n".into()));
                }
                self.on = true;
                self.member = true;
                self.pending_id = "wait".into();
                self.pending_name = "Phone".into();
                self.screen = Screen::Closed;
                self.set_member_flag("trip", true);
                self.set_member_flag("groceries", true);
                self.set_member_flag("scratch", false);
            }
            "scan" => {
                self.on = true;
                self.member = true;
                self.screen = Screen::Scan;
            }
            "choice" => self.screen = Screen::Choice,
            "start" => self.screen = Screen::Start,
            "words" => {
                self.words = Some(sample_words());
                self.wrote = true;
                self.screen = Screen::Words;
            }
            "check" => {
                self.words = Some(sample_words());
                self.wrote = true;
                self.go_check();
                let word = self
                    .words
                    .as_ref()
                    .and_then(|words| words.get(self.asks[0] as usize - 1))
                    .cloned()
                    .unwrap_or_default();
                self.pick(0, &word);
            }
            "list" | "list-sheet" => {
                self.on = true;
                self.member = true;
                self.list_note = true;
                self.screen = Screen::Closed;
                self.list_line =
                    "Your device list changed: Harbor was added, Ferry was removed.".into();
            }
            "removal" => {
                self.on = true;
                self.member = true;
                self.screen = Screen::Closed;
                self.pages = vec![
                    ("pantry".into(), "Pantry\noats\n".into()),
                    ("kept".into(), "Kept\nferry = 40\n".into()),
                    ("harbor".into(), "Harbor\ncake\n".into()),
                ];
                self.removal_ask = vec![
                    Tombstone {
                        id: "pantry".into(),
                        rev: 1,
                    },
                    Tombstone {
                        id: "kept".into(),
                        rev: 2,
                    },
                    Tombstone {
                        id: "harbor".into(),
                        rev: 3,
                    },
                ];
            }
            "ready" | "home" => {
                self.on = true;
                self.member = true;
                self.screen = Screen::Home;
                self.display_devices = Self::demo_devices();
            }
            "join" => self.screen = Screen::Join,
            "approve" => {
                self.pending_name = "Harbor phone".into();
                self.preview_readable = true;
                self.preview_masked = true;
                self.screen = Screen::Approve;
            }
            "recover" => self.screen = Screen::Recover,
            "paused" => {
                self.on = true;
                self.member = false;
                self.removed = true;
                self.screen = Screen::Removed;
            }
            "join-wait" => {
                self.preview_masked = true;
                self.screen = Screen::Waiting;
            }
            "remove" => {
                self.display_devices = Self::demo_devices();
                self.rename_id = "phone".into();
                self.screen = Screen::RemoveAsk;
            }
            "approve-timeout" => {
                self.pending_name = "Harbor phone".into();
                self.preview_readable = true;
                self.preview_masked = true;
                self.error = "That took too long. Your pages are still here.".into();
                self.screen = Screen::Approve;
            }
            "list-changed" => {
                self.on = true;
                self.member = true;
                self.list_note = true;
                self.screen = Screen::Home;
                self.display_devices = Self::demo_devices();
                self.list_line = "Harbor phone is now on the list.".into();
            }
            "off" => self.screen = Screen::OffAsk,
            "pass" | "pass-enter" => self.screen = Screen::PassEnter,
            "pass-set" => self.screen = Screen::PassSet,
            "keyring" => self.screen = Screen::Keyring,
            "key-unread" => {
                self.key_unread = true;
                self.error = "That copy could not be read.".into();
                self.screen = Screen::KeyUnread;
            }
            _ => self.screen = Screen::Intro,
        }
    }

    #[cfg(test)]
    pub fn set_origin(&mut self, origin: &str) {
        self.origin = origin.trim_end_matches('/').to_string();
        self.client.set_origin(&self.origin);
    }

    pub fn adopt(&mut self, local: LocalPages) {
        if local.doc.is_empty() {
            self.doc = omacus_doc::Library::new().save();
        } else {
            self.doc = local.doc;
        }
        self.pages = local.pages;
        self.locked = local.locked;
        self.sync_membership_lines();
    }

    pub fn open_intro(&mut self) {
        self.setup_route = None;
        self.error.clear();
        if self.pass_locked && self.pass_lock.is_none() {
            self.screen = Screen::PassEnter;
            return;
        }
        self.screen = Screen::Intro;
        self.mark("explainer");
    }

    pub fn not_now(&mut self) {
        self.phrase.zeroize();
        self.pass_buf.zeroize();
        self.pass_again.zeroize();
        self.join_code.zeroize();
        self.access.zeroize();
        self.wipe_words();
        self.setup_route = None;
        self.screen = Screen::Closed;
        self.pages_choice_from = None;
        // The reason a saved key did not open stays for the next visit.
        if !self.key_unread {
            self.error.clear();
        }
    }

    pub fn begin_setup(&mut self) {
        self.error.clear();
        if self.pass_lock.is_none() && keys::has_pass_file(&self.dir) {
            self.pass_locked = true;
            self.screen = Screen::PassEnter;
            return;
        }
        if self.pass_lock.is_none() && self.without_keyring {
            self.screen = Screen::PassSet;
            return;
        }
        if self.pass_lock.is_none() && self.needs_store_setup() {
            self.screen = Screen::Keyring;
            return;
        }
        self.screen = Screen::Choice;
        self.mark("choice");
    }

    pub fn start_setup(&mut self, route: Screen) {
        self.setup_route = Some(route);
        self.ask(Work::BeginSetup);
    }

    pub fn can_go_back(&self) -> bool {
        matches!(
            self.screen,
            Screen::Start
                | Screen::Join
                | Screen::Recover
                | Screen::Words
                | Screen::Check
                | Screen::PrintWords
                | Screen::PassSet
                | Screen::Keyring
                | Screen::PagesHere
                | Screen::Rename
                | Screen::RenameVault
                | Screen::RemoveAsk
                | Screen::OffAsk
                | Screen::OffFailed
                | Screen::Invite
                | Screen::Scan
        )
    }

    pub fn go_back(&mut self) {
        if self.frozen {
            return;
        }
        match self.screen {
            Screen::Start | Screen::Join | Screen::Recover | Screen::Keyring => {
                self.access.zeroize();
                self.phrase.zeroize();
                self.join_code.zeroize();
                self.wipe_words();
                if self.removed {
                    self.screen = Screen::Removed;
                } else {
                    self.open_intro();
                }
            }
            Screen::PassSet => self.back_from_pass(),
            Screen::Words => self.screen = Screen::Start,
            Screen::Check | Screen::PrintWords => self.screen = Screen::Words,
            Screen::PagesHere => self.back_from_pages(),
            Screen::Scan => self.type_instead(),
            Screen::Rename
            | Screen::RenameVault
            | Screen::RemoveAsk
            | Screen::OffAsk
            | Screen::OffFailed
            | Screen::Invite => self.show_home(),
            _ => return,
        }
        self.error.clear();
    }

    /// The key store is running, or this test asked for the setup step.
    /// A passphrase file is not chosen here.
    fn needs_store_setup(&self) -> bool {
        #[cfg(test)]
        if self.needs_key_setup {
            return true;
        }
        keys::key_store_needs_setup()
    }

    /// One-time key store setup. The passphrase file is not created here.
    pub fn prepare_keyring(&mut self) -> Result<(), String> {
        self.error.clear();
        #[cfg(test)]
        {
            self.needs_key_setup = false;
            if self.approval_sent {
                return self.retry_key_write();
            }
            self.screen = Screen::Choice;
            self.mark("choice");
            Ok(())
        }
        #[cfg(not(test))]
        {
            match keys::prepare_keyring() {
                Ok(()) => {
                    if self.approval_sent {
                        return self.retry_key_write();
                    }
                    self.screen = Screen::Choice;
                    self.mark("choice");
                    Ok(())
                }
                Err(error) => {
                    self.error = error;
                    self.screen = Screen::Keyring;
                    Err(self.error.clone())
                }
            }
        }
    }

    /// The person asked for a passphrase file. This is never the default.
    pub fn choose_passphrase(&mut self) {
        self.error.clear();
        self.without_keyring = true;
        self.screen = Screen::PassSet;
    }

    pub fn choose_first(&mut self) {
        self.wipe_words();
        self.error.clear();
        match Desk::start_new() {
            Ok(desk) => {
                self.words = desk.words().map(|words| words.map(str::to_string));
                self.desk = Some(desk);
                self.account.clear();
                self.revision = 0;
                self.slots.clear();
                self.screen = Screen::Start;
                self.mark("start");
            }
            Err(error) => self.error = error.message().to_string(),
        }
    }

    pub fn choose_join(&mut self) {
        self.error.clear();
        self.join_code.zeroize();
        self.screen = Screen::Join;
        self.mark("join");
    }

    pub fn choose_recover(&mut self) {
        self.error.clear();
        self.screen = Screen::Recover;
        self.mark("recover");
    }

    pub fn set_name(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() || name.chars().any(|ch| ch.is_control()) {
            return;
        }
        if name != self.self_name {
            self.self_name = name.to_string();
            self.self_rev = self.self_rev.saturating_add(1);
        }
    }

    pub fn set_vault_name(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        if name != self.vault_name {
            self.vault_name = name.to_string();
            self.name_rev = self.name_rev.saturating_add(1);
            self.dirty = true;
        }
    }

    #[cfg(test)]
    pub fn set_access(&mut self, code: &str) {
        self.access = code.trim().to_string();
    }

    pub fn continue_access(&mut self) -> Result<(), String> {
        self.error.clear();
        self.mark("invite-only");
        match self
            .client
            .open("POST", "/v1/access", Some(json!({ "code": self.access })))
        {
            Ok(_) => {
                self.screen = Screen::Words;
                self.mark("words");
                Ok(())
            }
            Err(error) => {
                self.error = if error.to_lowercase().contains("invite") {
                    "That invite code didn't work. Check it and try again.".into()
                } else {
                    error
                };
                Err(self.error.clone())
            }
        }
    }

    pub fn set_wrote(&mut self, wrote: bool) {
        self.wrote = wrote;
    }

    pub fn go_check(&mut self) {
        if !self.wrote {
            return;
        }
        let Some(words) = self.words.clone() else {
            return;
        };
        let (asks, choices) = match word_check(&words, random_index) {
            Ok(check) => check,
            Err(error) => {
                self.error = error;
                return;
            }
        };
        self.error.clear();
        self.asks = asks;
        self.choices = choices;
        self.picks = [None, None, None];
        self.screen = Screen::Check;
        self.mark("check");
    }

    pub fn pick(&mut self, which: usize, word: &str) {
        if which < 3 {
            self.picks[which] = Some(word.to_string());
        }
    }

    pub fn picked(&self, which: usize) -> Option<&str> {
        self.picks.get(which).and_then(|word| word.as_deref())
    }

    pub fn confirm(&mut self) -> Result<(), String> {
        self.error.clear();
        if self.choices.len() != 3 {
            return Err("Pick the three words first.".into());
        }
        let Some(words) = self.words.clone() else {
            return Err("Those words are not recovery words.".into());
        };
        for (i, n) in self.asks.iter().enumerate() {
            let want = words.get(*n as usize - 1).map(String::as_str).unwrap_or("");
            let got = self.picks[i].as_deref().unwrap_or("");
            if got != want {
                self.error = format!("That's not word {n}. Look at your paper and try again.");
                return Err(self.error.clone());
            }
        }
        let owned: Vec<(u8, String)> = self
            .asks
            .iter()
            .enumerate()
            .map(|(i, n)| (*n, self.picks[i].clone().unwrap_or_default()))
            .collect();
        let refs: Vec<(u8, &str)> = owned.iter().map(|(n, word)| (*n, word.as_str())).collect();
        let desk = self.desk.as_mut().ok_or("Sync is off.")?;
        // The record from this call seals a sample page. It is not uploaded.
        desk.confirm_saved(&refs)
            .map_err(|e| e.message().to_string())?;
        self.account = self
            .desk
            .as_ref()
            .and_then(Desk::account_hex)
            .unwrap_or_default();
        self.wipe_words();
        if self.pages.iter().any(|(id, _)| !self.locked.contains(id)) {
            self.pages_choice_from = None;
            self.screen = Screen::PagesHere;
            self.mark("pages-here");
        } else {
            self.publish_first()?;
            self.screen = Screen::Ready;
            self.mark("ready");
        }
        Ok(())
    }

    pub fn choose_setup_pages(&mut self, work: Work) {
        self.error.clear();
        if matches!(work, Work::Recover) {
            let mut check = desk::check_phrase(&self.phrase);
            check.normalized.zeroize();
            if !check.ok {
                self.error = check.message;
                return;
            }
        }
        if !self.pages.is_empty() {
            self.pages_choice_from = Some(self.screen);
            self.screen = Screen::PagesHere;
        } else {
            self.ask(work);
        }
    }

    pub fn back_from_pages(&mut self) {
        self.screen = self.pages_choice_from.take().unwrap_or(Screen::Choice);
    }

    pub fn bring(&mut self) -> Result<(), String> {
        self.finish_page_choice(true)
    }

    pub fn leave_files(&mut self) -> Result<(), String> {
        self.finish_page_choice(false)
    }

    fn finish_page_choice(&mut self, bring: bool) -> Result<(), String> {
        for (id, _) in self.pages.clone() {
            self.set_member_flag(&id, bring && !self.locked.contains(&id));
        }
        match self.pages_choice_from.take() {
            Some(Screen::Match) => {
                self.screen = Screen::Match;
                return self.accept_match();
            }
            Some(Screen::Recover) => {
                self.screen = Screen::Recover;
                return self.recover();
            }
            _ => {}
        }
        self.publish_first()?;
        self.screen = Screen::Ready;
        self.mark("ready");
        Ok(())
    }

    pub fn done(&mut self) {
        self.screen = Screen::Closed;
    }

    pub fn show_home(&mut self) {
        if self.removed {
            self.screen = Screen::Removed;
            return;
        }
        if self.on {
            self.screen = Screen::Home;
            self.mark("devices");
        }
    }

    /// Sidebar and the collapsed cloud. Sync stays reachable after a pause.
    pub fn paused(&self) -> bool {
        self.removed
    }

    pub fn entry_visible(&self) -> bool {
        self.offer_setup() || self.on || self.removed || self.key_unread
    }

    pub fn entry_label(&self) -> &'static str {
        if self.on || self.removed || self.key_unread {
            "Sync"
        } else {
            "Turn on sync"
        }
    }

    /// Open the sync screen from the sidebar, the cloud, or the status pill.
    pub fn open_entry(&mut self) {
        if self.key_unread && self.desk.is_none() {
            self.screen = Screen::KeyUnread;
            return;
        }
        if self.removed {
            self.screen = Screen::Removed;
            return;
        }
        if !self.pending_id.is_empty() && self.screen == Screen::Closed {
            self.open_approve();
            return;
        }
        if self.offer_setup() && !self.on {
            self.open_intro();
            return;
        }
        self.show_home();
    }

    /// What the status pill does when it is tapped.
    pub fn status_opens_list(&self, now: Instant) -> bool {
        self.chip(now) == Chip::ListChanged
    }

    pub fn open_from_status(&mut self, now: Instant) {
        match self.chip(now) {
            Chip::Hidden | Chip::ListChanged => {}
            Chip::Waiting => self.open_approve(),
            // A dismissed pause still opens. A screen that is already open stays.
            Chip::Paused => self.screen = Screen::Removed,
            _ if self.screen != Screen::Closed => {}
            _ => self.open_entry(),
        }
    }

    /// The sentence under the pill. It names the state. It is not a second label.
    pub fn chip_hint(&self, now: Instant) -> String {
        match self.chip(now) {
            Chip::Hidden => String::new(),
            Chip::Live if !self.notice.is_empty() => self.notice.clone(),
            Chip::Live => "Connected to sync. Open Sync to check the last exchange.".into(),
            Chip::Syncing => {
                if self.busy {
                    "Saving these pages.".into()
                } else {
                    "Checking your other devices.".into()
                }
            }
            Chip::Offline => "Offline. Changes can sync when you reconnect.".into(),
            Chip::Paused => PAUSED_HINT.into(),
            Chip::NotSaved => {
                if self.error.is_empty() {
                    "The last save did not finish. Open Sync to try again.".into()
                } else {
                    self.error.clone()
                }
            }
            Chip::Waiting => "A phone or computer is waiting to join.".into(),
            Chip::ListChanged => "The list of phones and computers changed.".into(),
        }
    }

    /// The join request has numbers and four words. A saved-copy error is separate.
    pub fn request_readable(&self) -> bool {
        if self.preview_readable {
            return true;
        }
        if self.pending_device.is_empty() {
            return false;
        }
        let numbers = desk::code_for_device(&self.pending_device).unwrap_or_default();
        !numbers.is_empty() && self.four_words().split_whitespace().count() == 4
    }

    pub fn preview_masked(&self) -> bool {
        self.preview_masked
    }

    pub fn copy_note(&self) -> &'static str {
        if !self.request_readable() && self.screen == Screen::Approve {
            return REQUEST_UNREADABLE;
        }
        if self.error == COPY_UNREADABLE {
            COPY_NOTE
        } else {
            ""
        }
    }

    /// Ask the server once more. This does not add a device and does not delete pages.
    pub fn check_again(&mut self) -> Result<(), String> {
        self.error.clear();
        let listed = self.desk.as_ref().is_some_and(Desk::member);
        if listed {
            self.removed = false;
            self.member = true;
            self.on = true;
        }
        match self.pull_if_newer() {
            Ok(()) if !self.removed && self.member => {
                self.screen = Screen::Home;
                self.save_book();
                Ok(())
            }
            Ok(()) => {
                self.screen = if self.removed {
                    Screen::Removed
                } else {
                    Screen::Home
                };
                Ok(())
            }
            Err(error) => {
                if listed && self.desk.as_ref().is_some_and(Desk::member) {
                    self.removed = false;
                    self.member = true;
                    self.on = true;
                }
                self.screen = if self.removed {
                    Screen::Removed
                } else {
                    Screen::Home
                };
                Err(error)
            }
        }
    }

    pub fn copy_words(&mut self) -> Result<String, String> {
        let Some(words) = &self.words else {
            return Err("Copy didn't work. Write the words down.".into());
        };
        let text = numbered(words);
        copy_secret(&text, "Copy didn't work. Write the words down.")
    }

    pub fn copy_invite(&mut self) -> Result<String, String> {
        let code = self.invite_code.clone();
        if code.is_empty() {
            return Err("Copy didn't work. Type the code on the other device.".into());
        }
        copy_secret(
            &code,
            "Copy didn't work. Type the code on the other device.",
        )
    }

    pub fn print_words(&mut self) -> Result<PrintJob, String> {
        let Some(words) = &self.words else {
            return Err("Print didn't work. Write the words down.".into());
        };
        let text = numbered(words);
        deliver_print(&text)
    }

    pub fn words_grid(&self) -> Option<&[String; 12]> {
        self.words.as_ref()
    }

    pub fn asks(&self) -> [u8; 3] {
        self.asks
    }

    pub fn choice_list(&self, which: usize) -> &[String] {
        self.choices.get(which).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn start_invite(&mut self) -> Result<(), String> {
        self.error.clear();
        if !self.leader_ok() {
            return Err("This window is watching. The other window approves.".into());
        }
        let mut secret = random_bytes::<8>()?;
        secret = invite::canonical(&secret);
        let code = invite::encode_code(&secret);
        let hash = invite::hash_hex(&secret);
        let account = self.account.clone();
        let path = format!("/v1/mailboxes/{account}/invites");
        let desk = self.desk.as_ref().ok_or("Sync is off.")?;
        self.client
            .signed(desk, "POST", &path, Some(json!({ "hash": hash })), &[])?;
        let link = desk::join_link(&self.page_origin, &self.origin, &account, &code)
            .map_err(|e| e.message().to_string())?;
        secret.zeroize();
        self.invite_code = code;
        self.invite_link = link;
        self.invite_at = Some(Instant::now());
        self.screen = Screen::Invite;
        self.mark("scan");
        Ok(())
    }

    /// A code is out and nobody has typed it yet. A join is not a write, so
    /// the socket says nothing about it. With the socket up this computer
    /// only asked every half minute, and the approval showed up that late.
    pub fn invite_open(&self) -> bool {
        self.on
            && self.pending_id.is_empty()
            && self
                .invite_at
                .is_some_and(|at| at.elapsed() < Duration::from_secs(INVITE_SECS))
    }

    pub fn invite_code(&self) -> &str {
        &self.invite_code
    }

    #[cfg(test)]
    pub fn invite_link(&self) -> &str {
        &self.invite_link
    }

    pub fn invite_modules(&self) -> Result<Vec<bool>, String> {
        qr::modules(&self.invite_link)
    }

    #[cfg(test)]
    pub fn open_scan(&mut self) {
        self.screen = Screen::Scan;
        self.mark("scan");
    }

    pub fn type_instead(&mut self) {
        self.screen = Screen::Join;
    }

    #[cfg(test)]
    pub fn camera_open(&self) -> bool {
        if std::env::var("OMACUS_SYNC_CAMERA").ok().as_deref() == Some("off") {
            return false;
        }
        #[cfg(target_os = "linux")]
        {
            Path::new("/dev/video0").exists()
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }

    pub fn submit_join(&mut self, code: &str) -> Result<(), String> {
        self.error.clear();
        let code = code.trim();
        if code.is_empty() {
            self.error = "That code didn't work. Check it on the other phone or computer.".into();
            return Err(self.error.clone());
        }
        let desk = Desk::start_join().map_err(|e| e.message().to_string())?;
        let device = desk.public_device();
        let proof = invite::decode_code(code).ok_or_else(|| {
            "That code didn't work. Check it on the other phone or computer.".to_string()
        })?;
        let mac = invite::proof(&proof, &device);
        let body = json!({
            "code": code,
            "device": wire::b64(&device),
            "name": self.self_name,
            "proof": wire::b64(&mac),
        });
        let created = match self.client.open("POST", "/v1/join", Some(body)) {
            Ok(reply) => reply,
            Err(_) => {
                self.error =
                    "That code didn't work. Check it on the other phone or computer.".into();
                return Err(self.error.clone());
            }
        };
        self.account = created
            .json
            .get("account")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        self.join_id = created
            .json
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        self.join_proof = wire::b64(&mac);
        self.join_code = desk.pairing_code();
        self.desk = Some(desk);
        self.screen = Screen::Waiting;
        self.mark("waiting");
        Ok(())
    }

    #[cfg(test)]
    pub fn submit_scanned(&mut self, payload: &str) -> Result<(), String> {
        let (_origin, _account, code) = qr::parse_join(payload).ok_or_else(|| {
            "That code didn't work. Check it on the other phone or computer.".to_string()
        })?;
        self.submit_join(&code)
    }

    pub fn sync_now(&mut self) -> Result<(), String> {
        if !self.on {
            return Ok(());
        }
        let result = if self.dirty {
            self.push()
        } else {
            self.pull_if_newer()
        };
        if result.is_ok() {
            self.observe_list();
            self.note_opened(now_secs());
        }
        result
    }

    pub fn last_exchange(&self) -> Option<Duration> {
        self.last_exchange.map(|at| at.elapsed())
    }

    pub fn poll(&mut self) -> Result<(), String> {
        self.observe_list();
        if self.screen == Screen::Waiting && !self.join_id.is_empty() {
            return self.poll_join();
        }
        if self.invite_open() && self.screen != Screen::Approve {
            let _ = self.poll_requests();
        }
        if self.member && self.leader_ok() && self.on {
            #[cfg(not(test))]
            self.ensure_live();
            if let Err(error) = self.sync_now() {
                self.offline = error.starts_with("Offline");
                if !self.offline {
                    self.error = error;
                }
            }
        }
        Ok(())
    }

    #[cfg(not(test))]
    fn ensure_live(&mut self) {
        if self.live.connected() || self.account.is_empty() {
            return;
        }
        let Some(desk) = self.desk.as_ref() else {
            return;
        };
        let path = format!("/v1/mailboxes/{}/live", self.account);
        let Ok(auth) = desk.sign_request("GET", &path, b"") else {
            return;
        };
        let (scheme, host) = if let Some(host) = self.origin.strip_prefix("https://") {
            ("wss://", host)
        } else if let Some(host) = self.origin.strip_prefix("http://") {
            ("ws://", host)
        } else {
            return;
        };
        let url = format!(
            "{scheme}{host}{path}?device={}&time={}&nonce={}&signature={}",
            auth.device, auth.time, auth.nonce, auth.signature
        );
        self.live.offer(url);
    }

    fn poll_join(&mut self) -> Result<(), String> {
        self.ensure_pass()?;
        let account = self.account.clone();
        let id = self.join_id.clone();
        let path = format!("/v1/mailboxes/{account}/requests/{id}");
        let proof = self.join_proof.clone();
        let reply = match self
            .client
            .open_headers("GET", &path, None, &[("X-Omacus-Proof", proof)])
        {
            Ok(reply) => reply,
            Err(message) => {
                if super::live::join_status(Some(message.as_str()), "") == "expired"
                    && message == "No pages for that yet."
                {
                    self.expire_join();
                    return Err(self.error.clone());
                }
                return Err(message);
            }
        };
        let state = reply
            .json
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("");
        match super::live::join_status(None, state) {
            "open" if state == "pending" => {
                self.error.clear();
                return Ok(());
            }
            "rejected" => {
                self.error = "That phone or computer said no.".into();
                self.join_id.clear();
                self.screen = Screen::Join;
                return Err(self.error.clone());
            }
            "open" => {}
            _ => {
                self.expire_join();
                return Err(self.error.clone());
            }
        }
        let chain = reply
            .json
            .get("chain")
            .and_then(Value::as_str)
            .unwrap_or("");
        let wrap = reply.json.get("wrap").and_then(Value::as_str).unwrap_or("");
        self.pending_device = wire::unb64(chain)?;
        self.pending_name = wrap.to_string();
        // The approving computer publishes this device onto the list first.
        // Until that record is readable, stay on the waiting screen.
        if self.fetch_mailbox().is_err() {
            return Ok(());
        }
        let done = format!("/v1/mailboxes/{account}/requests/{id}");
        let desk = self.desk.as_ref().ok_or("Sync is off.")?;
        self.client
            .signed(desk, "POST", &done, Some(json!({ "done": true })), &[])?;
        self.error.clear();
        self.screen = Screen::Match;
        self.mark("approve");
        Ok(())
    }

    fn expire_join(&mut self) {
        self.error = "That code expired. Ask for a new one on the other phone or computer.".into();
        self.join_id.clear();
        self.screen = Screen::Join;
    }

    pub fn accept_match(&mut self) -> Result<(), String> {
        self.error.clear();
        if let Some(desk) = self.desk.as_mut() {
            desk.confirm_link();
        }
        let chain = self.pending_device.clone();
        let wrap = wire::unb64(&self.pending_name)?;
        let mailbox = self.fetch_mailbox()?;
        let record = wire::unb64(
            mailbox
                .json
                .get("record")
                .and_then(Value::as_str)
                .unwrap_or(""),
        )?;
        self.revision = mailbox
            .json
            .get("revision")
            .and_then(Value::as_u64)
            .unwrap_or(self.revision);
        let plan = {
            let desk = self.desk.as_mut().ok_or("Sync is off.")?;
            desk.approval_plan(&chain, &wrap, &record)
                .map_err(|e| e.message().to_string())?
        };
        let incoming = self.fetch_objects(&plan.want)?;
        let (packed, slots) = {
            let desk = self.desk.as_mut().ok_or("Sync is off.")?;
            if plan.legacy {
                (plan.packed, Vec::new())
            } else {
                desk.approval_finish(&record, &incoming)
                    .map_err(|e| e.message().to_string())?
            }
        };
        self.slots = slots;
        self.install_joined(&packed)?;
        self.member = true;
        self.on = true;
        self.removed = false;
        self.leader = lock_leader(&self.dir);
        self.save_secret()?;
        self.save_book();
        if self.clash.is_some() {
            self.screen = Screen::Clash;
            self.mark("clash");
            return Ok(());
        }
        self.dirty = true;
        let _ = self.push();
        self.screen = Screen::Home;
        self.mark("devices");
        Ok(())
    }

    pub fn numbers(&self) -> String {
        if self.screen == Screen::Match
            || (!self.join_code.is_empty() && self.screen == Screen::Waiting)
        {
            return self.join_code.clone();
        }
        if !self.pending_device.is_empty() && self.screen == Screen::Approve {
            return desk::code_for_device(&self.pending_device).unwrap_or_default();
        }
        self.desk
            .as_ref()
            .map(Desk::pairing_code)
            .unwrap_or_default()
    }

    pub fn four_words(&self) -> String {
        if let Some(words) = self
            .desk
            .as_ref()
            .and_then(|desk| desk.account_words().ok())
            && !words.is_empty()
        {
            return words;
        }
        let Some(id) = account_id(&self.account) else {
            return String::new();
        };
        omacus_engine::sync_keys::account_fingerprint(&id).join(" ")
    }

    pub fn poll_requests(&mut self) -> Result<(), String> {
        if !self.leader_ok() || self.account.is_empty() || !self.invite_open() {
            return Ok(());
        }
        let Some(secret) = invite::decode_code(&self.invite_code) else {
            return Ok(());
        };
        let account = self.account.clone();
        let path = format!("/v1/mailboxes/{account}/requests");
        let desk = self.desk.as_ref().ok_or("Sync is off.")?;
        let reply = self.client.signed(desk, "GET", &path, None, &[])?;
        let Some(list) = reply.json.get("requests").and_then(Value::as_array) else {
            return Ok(());
        };
        let Some((row, device)) = list.iter().find_map(|row| {
            if row["state"].as_str()? != "pending" {
                return None;
            }
            let device = wire::unb64(row["device"].as_str()?).ok()?;
            let proof = wire::unb64(row["proof"].as_str()?).ok()?;
            invite::proof_matches(&secret, &device, &proof).then_some((row, device))
        }) else {
            if self.screen == Screen::Closed {
                self.pending_id.clear();
            }
            return Ok(());
        };
        self.pending_id = row
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        self.pending_name = row
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        self.pending_device = device;
        self.reveal_request();
        self.mark("waiting");
        Ok(())
    }

    /// The code on the invite screen was just typed on the other device, so
    /// the approval is the next thing to show. That screen used to stay on
    /// the code, and the request waited behind it until the card was closed.
    fn reveal_request(&mut self) {
        if matches!(self.screen, Screen::Closed | Screen::Invite) && !self.pending_id.is_empty() {
            self.screen = Screen::Approve;
        }
    }

    pub fn open_approve(&mut self) {
        if !self.pending_id.is_empty() {
            self.screen = Screen::Approve;
            self.mark("approve");
        }
    }

    pub fn approve(&mut self) -> Result<(), String> {
        self.error.clear();
        if self.approval_sent {
            return self.retry_key_write();
        }
        if !self.leader_ok() {
            return Err("This window is watching. The other window approves.".into());
        }
        if self.pending_id.is_empty() {
            return Ok(());
        }
        let device = self.pending_device.clone();
        let numbers = desk::code_for_device(&device).unwrap_or_default();
        if numbers.is_empty() || self.four_words().split_whitespace().count() != 4 {
            self.error = "Those numbers don't match.".into();
            return Err(self.error.clone());
        }
        let desk = self.desk.as_mut().ok_or("Sync is off.")?;
        let mut prior = desk.export_local().ok();
        let approval = desk.approve_new(&device).map_err(|e| {
            prior.zeroize();
            e.message().to_string()
        })?;
        if let Ok(id) = <[u8; 16]>::try_from(device.get(..16).unwrap_or(&[])) {
            let asked = self.pending_name.clone();
            if let Some(row) = self.meta_device_mut(&id)
                && !asked.is_empty()
            {
                row.name = asked;
            }
        }
        if let Err(error) = self.seal_and_publish_approval(&approval.chain, &approval.wrap) {
            if !self.approval_sent {
                self.restore_desk(prior.take());
            }
            prior.zeroize();
            return Err(error);
        }
        prior.zeroize();
        self.pending_id.clear();
        self.pending_device.clear();
        self.screen = Screen::Home;
        self.mark("approve");
        self.observe_list();
        Ok(())
    }

    pub fn deny(&mut self) -> Result<(), String> {
        if self.pending_id.is_empty() {
            self.screen = Screen::Home;
            return Ok(());
        }
        let account = self.account.clone();
        let id = self.pending_id.clone();
        let path = format!("/v1/mailboxes/{account}/requests/{id}");
        let desk = self.desk.as_ref().ok_or("Sync is off.")?;
        let _ = self
            .client
            .signed(desk, "POST", &path, Some(json!({ "reject": true })), &[])?;
        self.pending_id.clear();
        self.pending_device.clear();
        self.invite_code.clear();
        self.invite_at = None;
        self.screen = Screen::Home;
        Ok(())
    }

    pub fn ask_remove(&mut self, id: &str) {
        if !self.devices().iter().any(|row| row.id == id && !row.here) {
            return;
        }
        self.rename_id = id.to_string();
        self.screen = Screen::RemoveAsk;
    }

    pub fn remove_device(&mut self, id: &str) -> Result<(), String> {
        if !self.devices().iter().any(|row| row.id == id && !row.here) {
            return Err("That device is no longer linked.".into());
        }
        let bytes = wire::hex_id(id)?;
        {
            let desk = self.desk.as_mut().ok_or("Sync is off.")?;
            desk.remove_listed(&bytes)
                .map_err(|e| e.message().to_string())?;
        }
        self.dirty = true;
        self.push()?;
        self.screen = Screen::Home;
        self.mark("devices");
        self.observe_list();
        Ok(())
    }

    pub fn begin_rename(&mut self, id: &str) {
        let Some(row) = self.devices().into_iter().find(|row| row.id == id) else {
            return;
        };
        self.rename_id = id.to_string();
        self.rename_text = row.name;
        self.screen = Screen::Rename;
    }

    pub fn rename_vault(&mut self) {
        self.rename_text.clone_from(&self.vault_name);
        self.screen = Screen::RenameVault;
    }

    pub fn save_rename(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err("Enter a name.".into());
        }
        if self.screen == Screen::RenameVault {
            self.set_vault_name(name);
            self.show_home();
            return self.push();
        }
        if !self.devices().iter().any(|row| row.id == self.rename_id) {
            return Err("That device is no longer linked.".into());
        }
        let id = wire::hex_id(&self.rename_id).ok();
        if let Some(id) = id {
            let mine = self.desk.as_ref().is_some_and(|desk| id == self_id(desk));
            if mine {
                self.set_name(name);
            }
            if let Some(row) = self.meta_device_mut(&id) {
                row.name = name.to_string();
                row.rev = row.rev.saturating_add(1);
            }
        }
        self.dirty = true;
        self.push()?;
        self.screen = Screen::Home;
        self.mark("devices");
        Ok(())
    }

    pub fn ask_off(&mut self) {
        self.screen = Screen::OffAsk;
        self.mark("off");
    }

    pub fn turn_off(&mut self) -> Result<(), String> {
        self.error.clear();
        // Read the latest list first. A phone that joined after this computer
        // last saved has a longer list, and the server refuses an older one.
        for _ in 0..2 {
            if self.pull_if_newer().is_err() {
                return self.leave_failed();
            }
            if self.removed {
                self.forget_local();
                return Ok(());
            }
            let id = self.desk.as_ref().map(self_id).ok_or("Sync is off.")?;
            let mut prior = self.desk.as_ref().and_then(|desk| desk.export_local().ok());
            let was_dirty = self.dirty;
            // Stay a member until the server accepts the shorter list. Clearing
            // membership first makes push skip the request and drop the key.
            let pushed = (|| {
                let desk = self.desk.as_mut().ok_or("Sync is off.")?;
                desk.remove_listed(&id)
                    .map_err(|e| e.message().to_string())?;
                self.dirty = true;
                self.push_attempt(false)
            })();
            match pushed {
                Ok(()) => {
                    if let Some(bytes) = &mut prior {
                        bytes.zeroize();
                    }
                    self.forget_local();
                    return Ok(());
                }
                Err(error) if error.contains("out of date") => {
                    self.restore_desk(prior);
                    self.dirty = was_dirty;
                }
                Err(_) => {
                    self.restore_desk(prior);
                    self.dirty = was_dirty;
                    return self.leave_failed();
                }
            }
        }
        self.leave_failed()
    }

    fn restore_desk(&mut self, prior: Option<Vec<u8>>) {
        let Some(mut bytes) = prior else {
            return;
        };
        if let Ok(desk) = Desk::import_local(&bytes) {
            self.desk = Some(desk);
        }
        bytes.zeroize();
    }

    fn leave_failed(&mut self) -> Result<(), String> {
        self.error = format!(
            "Couldn't reach sync, so {} is still on the list. Try again, or turn off only here. Another phone or computer can still remove this one.",
            self.self_name
        );
        self.screen = Screen::OffFailed;
        Err(self.error.clone())
    }

    /// Drop this device's credential without sending changes to the vault.
    pub fn clear_local_key(&mut self) -> Result<(), String> {
        keys::remove(&self.dir)?;
        self.leader = None;
        self.desk = None;
        self.on = false;
        self.member = false;
        Ok(())
    }

    pub fn turn_off_here(&mut self) {
        self.forget_local();
        self.mark("off");
    }

    fn forget_local(&mut self) {
        self.last_exchange = None;
        self.notice.clear();
        let _ = keys::remove(&self.dir);
        self.pass_lock = None;
        self.pass_locked = false;
        self.pass_buf.zeroize();
        self.pass_again.zeroize();
        self.pass_buf.clear();
        self.pass_again.clear();
        let _ = fs::remove_file(self.dir.join("sync").join("outbox.bin"));
        let _ = fs::remove_file(self.dir.join("sync/window.json"));
        self.desk = None;
        self.slots.clear();
        self.on = false;
        self.member = false;
        self.removed = false;
        self.offline = false;
        self.busy = false;
        self.saving_since = None;
        self.leader = None;
        self.screen = Screen::Closed;
        self.wipe_words();
        self.phrase.zeroize();
        self.phrase.clear();
        self.save_book();
    }

    #[cfg(test)]
    pub fn set_phrase(&mut self, text: &str) {
        self.phrase = text.to_string();
    }

    #[cfg(test)]
    pub fn testing_without_keyring(&mut self) {
        self.without_keyring = true;
    }

    #[cfg(test)]
    pub fn testing_needs_key_setup(&mut self) {
        self.needs_key_setup = true;
        self.without_keyring = false;
    }

    #[cfg(test)]
    pub fn set_pass_fields(&mut self, password: &str, again: &str) {
        self.pass_buf = password.to_string();
        self.pass_again = again.to_string();
    }

    #[cfg(test)]
    pub fn testing_rewrap_pass(&mut self, password: &str) -> Result<(), String> {
        self.without_keyring = true;
        let plain =
            keys::load(&self.dir)?.ok_or_else(|| "That copy could not be read.".to_string())?;
        let lock = keys::new_pass_lock(password)?;
        keys::write_pass(&self.dir, &plain, &lock)?;
        self.pass_lock = Some(lock);
        Ok(())
    }

    #[cfg(test)]
    pub fn desk_open(&self) -> bool {
        self.desk.is_some()
    }

    #[cfg(test)]
    pub fn account_id(&self) -> &str {
        &self.account
    }

    pub fn recover(&mut self) -> Result<(), String> {
        self.error.clear();
        self.notice.clear();
        self.ensure_pass()?;
        let check = desk::check_phrase(&self.phrase);
        if !check.ok {
            self.error = check.message;
            return Err(self.error.clone());
        }
        let mut desk =
            Desk::start_recovery(&check.normalized).map_err(|e| e.message().to_string())?;
        let account = desk.accept_phrase().map_err(|e| e.message().to_string())?;
        self.phrase.zeroize();
        self.phrase.clear();
        self.account = account;
        self.desk = Some(desk);
        let mailbox = self.fetch_mailbox()?;
        let record = wire::unb64(
            mailbox
                .json
                .get("record")
                .and_then(Value::as_str)
                .unwrap_or(""),
        )?;
        self.revision = mailbox
            .json
            .get("revision")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let peeked = {
            let desk = self.desk.as_mut().ok_or("Sync is off.")?;
            desk.recovery_peek(&record)
                .map_err(|e| e.message().to_string())?
        };
        let packed = if peeked.partial {
            self.notice = PARTIAL_NOTE.to_string();
            let local = self.packed_bytes()?;
            let desk = self.desk.as_mut().ok_or("Sync is off.")?;
            let record = desk
                .reestablish_pages(&local)
                .map_err(|e| e.message().to_string())?;
            self.slots.clear();
            self.publish_record(&record, &[], &[])?;
            local
        } else {
            let incoming = self.fetch_objects(&peeked.want)?;
            let (packed, slots) = {
                let desk = self.desk.as_mut().ok_or("Sync is off.")?;
                desk.recovery_apply(&record, &incoming)
                    .map_err(|e| e.message().to_string())?
            };
            self.slots = slots;
            packed
        };
        if !peeked.partial {
            self.install_joined(&packed)?;
            self.member = self.desk.as_ref().is_some_and(Desk::member);
            self.on = true;
            self.removed = false;
            self.leader = lock_leader(&self.dir);
            self.save_secret()?;
            self.save_book();
            self.dirty = true;
            let _ = self.push();
        } else {
            self.member = true;
            self.on = true;
            self.leader = lock_leader(&self.dir);
            self.save_secret()?;
            self.save_book();
        }
        self.screen = Screen::Home;
        self.mark("recover");
        Ok(())
    }

    pub fn note_edit(&mut self, id: &str, text: &str) {
        if let Some((_, page)) = self.pages.iter_mut().find(|(page, _)| page == id) {
            *page = text.to_string();
        } else {
            self.pages.push((id.to_string(), text.to_string()));
            if self.on {
                let inside = self.meta_in_vault(id) && !self.locked.contains(&id.to_string());
                self.set_member_flag(id, inside);
                self.tombstones.retain(|tomb| tomb.id != id);
                self.save_book();
            }
        }
        if let Ok(mut lib) = omacus_doc::Library::load(&self.doc)
            .or_else(|_| Ok::<_, String>(omacus_doc::Library::new()))
        {
            if lib.snapshot(id).as_deref() != Some(text) {
                lib.reconcile(id, text, None);
            }
            lib.note_written(id, text);
            self.doc = lib.save();
        }
        self.write_page(id, text);
        if self.on && self.meta_in_vault(id) {
            self.dirty = true;
            self.mark("merge");
        }
    }

    /// The window's copy of a page, which was `base` when the window and sync
    /// last held the same text, is now `text`. When the other device's lines
    /// reached sync in between, both are kept, and the text the window should
    /// show comes back. Sending `text` alone took those lines out again.
    pub fn note_edit_since(&mut self, id: &str, base: &str, text: &str) -> Option<String> {
        let theirs = self.page_text(id).map(str::to_string);
        let merged = match theirs {
            Some(theirs)
                if theirs != base && theirs != text && !self.locked.iter().any(|at| at == id) =>
            {
                omacus_doc::Library::load(&self.doc)
                    .ok()
                    .and_then(|mut lib| {
                        lib.reconcile(id, base, None);
                        lib.reconcile(id, text, Some(&theirs));
                        let merged = lib.snapshot(id)?;
                        self.doc = lib.save();
                        Some(merged)
                    })
            }
            _ => None,
        };
        match merged {
            Some(merged) => {
                self.note_edit(id, &merged);
                (merged != text).then_some(merged)
            }
            None => {
                self.note_edit(id, text);
                None
            }
        }
    }

    pub fn delete_page(&mut self, id: &str) {
        if self.frozen && self.member {
            self.defer_change(WindowChange::Delete(id.to_string()));
            return;
        }
        let path = self.dir.join("pages").join(format!("{id}.txt"));
        if let Ok(text) = fs::read_to_string(path)
            && let Err(error) = self.park_removed(&[(id.to_string(), text)])
        {
            self.error = error;
            return;
        }
        self.pages.retain(|(page, _)| page != id);
        self.restoring.retain(|page| page != id);
        if let Ok(mut lib) = omacus_doc::Library::load(&self.doc) {
            lib.remove_page(id);
            self.doc = lib.save();
        }
        // Deleted pages keep their vault so restoring a local page stays local.
        if self.meta_in_vault(id) {
            self.note_tombstone(id);
        }
        if self.on {
            self.dirty = true;
            self.save_book();
            self.mark("trash");
        }
    }

    fn note_tombstone(&mut self, id: &str) {
        if id.is_empty() {
            return;
        }
        let rev = self
            .tombstones
            .iter()
            .map(|tomb| tomb.rev)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        self.tombstones.retain(|tomb| tomb.id != id);
        self.tombstones.push(Tombstone {
            id: id.to_string(),
            rev,
        });
    }

    pub fn restore_page(&mut self, id: &str, text: &str) {
        if self.frozen && self.member {
            self.write_page(id, text);
            self.defer_change(WindowChange::Restore(id.to_string()));
            return;
        }
        self.tombstones.retain(|tomb| tomb.id != id);
        let inside = self.meta_in_vault(id);
        if inside && !self.restoring.iter().any(|page| page == id) {
            self.restoring.push(id.to_string());
        }
        self.note_edit(id, text);
        self.set_member_flag(id, inside);
        self.dirty = true;
        if self.on {
            self.save_book();
        }
        self.mark("trash");
    }

    pub fn set_in_set(&mut self, id: &str, inside: bool) {
        let inside = inside && !self.locked.iter().any(|locked| locked == id);
        self.set_member_flag(id, inside);
        if self.frozen && self.member {
            self.defer_change(WindowChange::Destination(id.to_string(), inside));
            return;
        }
        self.dirty = true;
        if self.on && !self.frozen {
            self.save_book();
        }
        self.mark("set");
    }

    #[cfg(test)]
    pub fn unlock_page(&mut self, id: &str) {
        self.locked.retain(|locked| locked != id);
        self.set_member_flag(id, true);
        self.dirty = true;
        self.screen = if self.screen == Screen::Locked {
            Screen::Home
        } else {
            self.screen
        };
        self.mark("locked");
    }

    pub fn leave_locked(&mut self) {
        if let Some(id) = self.locked.first().cloned() {
            self.set_member_flag(&id, false);
        }
        self.lock_settled = true;
        self.screen = Screen::PagesHere;
        self.mark("locked");
    }

    pub fn set_place(&mut self, page: &str, folder: Option<&str>) {
        self.set_places([(page, folder)]);
    }

    pub fn set_places<'a>(&mut self, moves: impl IntoIterator<Item = (&'a str, Option<&'a str>)>) {
        if let Ok(mut lib) = omacus_doc::Library::load(&self.doc)
            .or_else(|_| Ok::<_, String>(omacus_doc::Library::new()))
        {
            for (page, folder) in moves {
                lib.set_place(page, folder);
            }
            self.doc = lib.save();
        }
        self.dirty = true;
        self.mark("folders");
    }

    #[cfg(test)]
    pub fn ensure_folder(&mut self, id: &str, name: &str, parent: Option<&str>) {
        if let Ok(mut lib) = omacus_doc::Library::load(&self.doc)
            .or_else(|_| Ok::<_, String>(omacus_doc::Library::new()))
        {
            let mut folders = lib.folders();
            if !folders.iter().any(|folder| folder.id == id) {
                folders.push(omacus_doc::Folder {
                    id: id.to_string(),
                    name: name.to_string(),
                    parent: parent.map(str::to_string),
                });
                let seeds = folders
                    .iter()
                    .map(|folder| omacus_doc::FolderSeed {
                        id: folder.id.clone(),
                        name: folder.name.clone(),
                        parent: folder.parent.clone(),
                    })
                    .collect::<Vec<_>>();
                lib.set_folders(&seeds);
            }
            self.doc = lib.save();
        }
        self.dirty = true;
        self.mark("folders");
    }

    #[cfg(test)]
    pub fn place_of(&self, page: &str) -> Option<String> {
        omacus_doc::Library::load(&self.doc).ok()?.place_of(page)
    }

    pub fn keep_both(&mut self) -> Result<(), String> {
        let Some(clash) = self.clash.clone() else {
            return Ok(());
        };
        if let Some((_, text)) = self.pages.iter_mut().find(|(id, _)| id == &clash.local_id) {
            let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
            if lines.is_empty() {
                lines.push(format!("{}, this computer", clash.title));
            } else {
                lines[0] = format!("{}, this computer", clash.title);
            }
            *text = lines.join("\n");
            let id = clash.local_id.clone();
            let updated = text.clone();
            self.write_page(&id, &updated);
        }
        self.clash = None;
        self.dirty = true;
        self.push()?;
        self.screen = Screen::Home;
        self.mark("clash");
        Ok(())
    }

    pub fn leave_clash(&mut self) -> Result<(), String> {
        if let Some(clash) = self.clash.clone() {
            self.set_member_flag(&clash.local_id, false);
        }
        self.clash = None;
        self.dirty = true;
        self.push()?;
        self.screen = Screen::Home;
        self.mark("clash");
        Ok(())
    }

    pub fn chip(&self, now: Instant) -> Chip {
        if self.removed {
            return Chip::Paused;
        }
        if !self.on
            || matches!(
                self.screen,
                Screen::Intro
                    | Screen::Choice
                    | Screen::Start
                    | Screen::Words
                    | Screen::Check
                    | Screen::OffAsk
                    | Screen::OffFailed
                    | Screen::PassSet
                    | Screen::PassEnter
                    | Screen::Keyring
            )
        {
            return Chip::Hidden;
        }
        if !self.pending_id.is_empty() && self.screen == Screen::Closed {
            return Chip::Waiting;
        }
        if self.offline {
            return Chip::Offline;
        }
        // A failed save stays on the pill on every screen, including approval.
        // Live is a socket that is up. Syncing is the ordinary poll while that
        // socket is down. Offline is a request that could not reach the server.
        if !self.error.is_empty() && self.member {
            return Chip::NotSaved;
        }
        if self.busy
            && self
                .saving_since
                .is_some_and(|start| now.duration_since(start) >= Duration::from_secs(1))
        {
            return Chip::Syncing;
        }
        if self.list_note && self.member {
            return Chip::ListChanged;
        }
        if self.member && self.live.connected() {
            Chip::Live
        } else if self.member {
            Chip::Syncing
        } else {
            Chip::Hidden
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn socket_live(&self) -> bool {
        self.live.connected()
    }

    /// Say once per run that this computer opened the pages, so the other
    /// devices can tell one in use from one that has not been opened in weeks.
    fn note_opened(&mut self, now: u64) {
        if self.opened_noted || !self.member || !self.on || now == 0 {
            return;
        }
        let Some(id) = self
            .devices()
            .into_iter()
            .find(|row| row.here)
            .map(|row| row.id)
        else {
            return;
        };
        self.opened_noted = true;
        let Ok(mut lib) = omacus_doc::Library::load(&self.doc) else {
            return;
        };
        if !lib.note_seen(&id, now, OPENED_EVERY_SECS) {
            return;
        }
        self.doc = lib.save();
        let _ = fs::write(self.dir.join("library.automerge"), &self.doc);
        self.dirty = true;
    }

    /// The window sleeps between frames. This is how a notice from the other
    /// device wakes it, so the change shows without waiting for the next poll.
    pub fn wake_with(&self, call: impl Fn() + Send + 'static) {
        self.live.on_notice(call);
    }

    /// A notice arrived that this device has not pulled yet.
    pub fn remote_ready(&self) -> bool {
        let rev = self.live.revision();
        rev > self.revision && rev != self.live.acked()
    }

    pub fn ack_remote(&self) {
        self.live.ack(self.live.revision());
    }

    pub fn library_bytes(&self) -> Vec<u8> {
        self.doc.clone()
    }

    pub fn take_present(&mut self) -> Option<String> {
        self.pending_present.take()
    }

    /// Fold the sidebar, trash, handles, and settings into the sealed library.
    pub fn note_structural(&mut self, structural: &str) -> bool {
        let mut lib =
            omacus_doc::Library::load(&self.doc).unwrap_or_else(|_| omacus_doc::Library::new());
        if !lib.note_vault(structural) {
            return false;
        }
        self.doc = lib.save();
        let _ = fs::write(self.dir.join("library.automerge"), &self.doc);
        if self.on {
            self.dirty = true;
            self.save_book();
            self.mark("folders");
        }
        true
    }

    #[cfg(test)]
    pub fn set_socket_live(&self, on: bool) {
        self.live.set_connected(on);
    }

    /// Remember the first device list. Later changes stay noted until Got it.
    pub fn observe_list(&mut self) {
        let Some(desk) = self.desk.as_ref() else {
            return;
        };
        let Ok(rows) = desk.listed_devices() else {
            return;
        };
        let mut ids: Vec<String> = rows.into_iter().map(|(id, _, _)| id).collect();
        tidy_ids(&mut ids);
        if ids.is_empty() {
            return;
        }
        if self.seen.is_empty() {
            self.seen = ids;
            self.list_note = false;
            self.save_book();
            return;
        }
        self.list_note = list_ids_changed(&self.seen, &ids);
    }

    pub fn ack_list(&mut self) {
        if let Some(desk) = self.desk.as_ref()
            && let Ok(rows) = desk.listed_devices()
        {
            let mut ids: Vec<String> = rows.into_iter().map(|(id, _, _)| id).collect();
            tidy_ids(&mut ids);
            if !ids.is_empty() {
                self.seen = ids;
            }
        }
        self.list_note = false;
        self.save_book();
    }

    pub fn list_note_text(&self) -> &'static str {
        if self.list_note { LIST_NOTE } else { "" }
    }

    /// Names for the list-changed sheet. `added` and `removed` are device names.
    pub fn device_change_sentence(added: &[String], removed: &[String]) -> String {
        let mut parts = Vec::new();
        for name in added {
            if !name.is_empty() {
                parts.push(format!("{name} was added"));
            }
        }
        for name in removed {
            if !name.is_empty() {
                parts.push(format!("{name} was removed"));
            }
        }
        if parts.is_empty() {
            "Your device list changed.".to_string()
        } else {
            format!("Your device list changed: {}.", parts.join(", "))
        }
    }

    pub fn list_change_sentence_now(&self) -> String {
        if !self.list_line.is_empty() {
            return self.list_line.clone();
        }
        let current = self.devices();
        let mut added = Vec::new();
        let mut removed = Vec::new();
        for row in &current {
            if !self.seen.iter().any(|id| id == &row.id) {
                added.push(row.name.clone());
            }
        }
        for id in &self.seen {
            if !current.iter().any(|row| &row.id == id) {
                removed.push(
                    self.device_name(id)
                        .unwrap_or_else(|| "A phone or computer".to_string()),
                );
            }
        }
        Self::device_change_sentence(&added, &removed)
    }

    pub fn removal_count(&self) -> usize {
        if self.removal_ask.len() > 2 {
            self.removal_ask.len()
        } else {
            0
        }
    }

    pub fn removal_body(&self) -> String {
        removal_sentence(self.removal_count())
    }

    pub fn removal_titles(&self) -> Vec<String> {
        self.removal_ask
            .iter()
            .filter_map(|tomb| {
                self.pages
                    .iter()
                    .find(|(id, _)| id == &tomb.id)
                    .map(|(_, text)| crate::sheets::heading_of(text))
            })
            .collect()
    }

    /// Yes. The named pages move to Recently deleted, and the deletes are published.
    pub fn confirm_removal(&mut self) {
        let asked = std::mem::take(&mut self.removal_ask);
        if asked.len() <= 2 {
            self.removal_ask = asked;
            return;
        }
        let gone: Vec<(String, String)> = self
            .pages
            .iter()
            .filter(|(id, _)| asked.iter().any(|tomb| tomb.id == *id))
            .cloned()
            .collect();
        self.pages
            .retain(|(id, _)| !asked.iter().any(|tomb| tomb.id == *id));
        if let Ok(mut lib) = omacus_doc::Library::load(&self.doc) {
            for (id, _) in &gone {
                lib.remove_page(id);
            }
            self.doc = lib.save();
        }
        for tomb in &asked {
            if let Some(row) = self.tombstones.iter_mut().find(|have| have.id == tomb.id) {
                if tomb.rev >= row.rev {
                    row.rev = tomb.rev;
                }
            } else {
                self.tombstones.push(tomb.clone());
            }
        }
        self.tombstones
            .retain(|tomb| !self.pages.iter().any(|(id, _)| id == &tomb.id));
        if let Err(error) = self.park_removed(&gone).and_then(|_| self.write_pages()) {
            self.error = error;
            return;
        }
        self.dirty = true;
        self.save_book();
    }

    /// No. The pages stay, and this set of deletes does not ask again.
    pub fn decline_removal(&mut self) {
        let asked = std::mem::take(&mut self.removal_ask);
        if asked.is_empty() {
            return;
        }
        for tomb in &asked {
            if let Some(row) = self
                .removal_declined
                .iter_mut()
                .find(|have| have.id == tomb.id)
            {
                if tomb.rev > row.rev {
                    row.rev = tomb.rev;
                }
            } else {
                self.removal_declined.push(tomb.clone());
            }
        }
        self.tombstones
            .retain(|tomb| !asked.iter().any(|ask| ask.id == tomb.id));
        self.dirty = true;
        self.save_book();
    }

    pub fn offer_setup(&self) -> bool {
        self.pass_locked || (!self.on && !self.removed)
    }

    pub fn grouped(&self) -> bool {
        self.on
    }

    pub fn waiting(&self) -> bool {
        !self.pending_id.is_empty() && self.on
    }

    pub fn in_set(&self, id: &str) -> bool {
        if !self.on {
            return true;
        }
        self.meta_in_vault(id) && !self.locked.contains(&id.to_string())
    }

    pub fn pages(&self) -> &[(String, String)] {
        &self.pages
    }

    pub fn page_text(&self, id: &str) -> Option<&str> {
        self.pages
            .iter()
            .find(|(page, _)| page == id)
            .map(|(_, text)| text.as_str())
    }

    /// Page id and text, for a local proof. Sorted so two devices can be compared.
    pub fn status_pages(&self) -> Vec<(String, String)> {
        let mut pages = self.pages.clone();
        pages.sort_by(|left, right| left.0.cmp(&right.0));
        pages
    }

    pub fn has_pending(&self) -> bool {
        !self.pending_id.is_empty()
    }

    pub fn devices(&self) -> Vec<DeviceRow> {
        if !self.display_devices.is_empty() {
            return self.display_devices.clone();
        }
        let Ok(rows) = self
            .desk
            .as_ref()
            .ok_or(())
            .and_then(|desk| desk.listed_devices().map_err(|_| ()))
        else {
            return Vec::new();
        };
        let opened = omacus_doc::Library::load(&self.doc)
            .map(|lib| lib.seen())
            .unwrap_or_default();
        rows.into_iter()
            .map(|(id, _code, here)| {
                let name = self
                    .device_name(&id)
                    .unwrap_or_else(|| "Phone or computer".to_string());
                let seen = opened
                    .iter()
                    .find(|(device, _)| device == &id)
                    .map(|(_, at)| *at);
                DeviceRow {
                    id,
                    name,
                    here,
                    seen,
                }
            })
            .collect()
    }

    #[cfg(test)]
    pub fn sent_bodies(&self) -> &[String] {
        &self.client.sent
    }

    pub fn leader_ok(&self) -> bool {
        self.leader.is_some()
    }

    /// Six letters from the set id, the same on every device that shares it.
    pub fn set_mark(&self) -> String {
        set_fingerprint(&self.account)
    }

    pub fn vault_name(&self) -> &str {
        &self.vault_name
    }

    pub fn clash(&self) -> Option<&Clash> {
        self.clash.as_ref()
    }

    pub fn first_locked(&self) -> Option<&str> {
        self.locked.first().map(String::as_str)
    }

    pub fn pending_label(&self) -> &str {
        &self.pending_name
    }

    pub fn removing(&self) -> &str {
        &self.rename_id
    }

    pub fn lock_settled(&self) -> bool {
        self.lock_settled
    }

    pub fn locked_title(&self) -> String {
        self.locked
            .first()
            .and_then(|id| self.page_text(id))
            .map(crate::sheets::heading_of)
            .filter(|title| title != "Untitled" && title != "Locked page")
            .unwrap_or_else(|| "This page".to_string())
    }

    pub fn mark(&mut self, row: &'static str) {
        if PARITY_ROWS.contains(&row) && !self.covered.contains(&row) {
            self.covered.push(row);
        }
    }

    #[cfg(test)]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn publish_first(&mut self) -> Result<(), String> {
        self.error.clear();
        self.ensure_pass()?;
        self.sync_membership_lines();
        let packed = self.packed_bytes()?;
        let planned = {
            let desk = self.desk.as_mut().ok_or("Sync is off.")?;
            desk.seal_library(&packed, &self.slots)
                .map_err(|e| e.message().to_string())?
        };
        let record = {
            let desk = self.desk.as_ref().ok_or("Sync is off.")?;
            desk.library_record().map_err(|e| e.message().to_string())?
        };
        let objects = objects_json(&planned.objects);
        let drop = drop_json(&planned.drop_ids);
        let reply = if self.revision == 0 {
            let body = json!({
                "account": self.account,
                "record": wire::b64(&record),
                "code": self.access,
                "objects": objects,
            });
            let reply = self.client.open("POST", "/v1/mailboxes", Some(body))?;
            self.revision = reply
                .json
                .get("revision")
                .and_then(Value::as_u64)
                .unwrap_or(1);
            reply.json
        } else {
            self.publish_record(&record, &objects, &drop)?
        };
        self.slots = planned.slots;
        self.note_written_objects(&reply);
        self.last_exchange = Some(Instant::now());
        self.on = true;
        self.member = true;
        if self.leader.is_none() {
            self.leader = lock_leader(&self.dir);
        }
        self.access.zeroize();
        self.access.clear();
        self.remember_base();
        self.dirty = false;
        self.offline = false;
        self.save_secret()?;
        self.save_book();
        self.write_pages()?;
        Ok(())
    }

    fn push(&mut self) -> Result<(), String> {
        self.push_attempt(true)
    }

    fn push_attempt(&mut self, retry: bool) -> Result<(), String> {
        self.ensure_pass()?;
        if !self.leader_ok() {
            return Ok(());
        }
        if !self.member {
            return Ok(());
        }
        self.busy = true;
        self.saving_since = Some(Instant::now());
        let packed = self.packed_bytes()?;
        let generation = self.desk.as_ref().map(Desk::generation).unwrap_or(0);
        let planned = {
            let Some(desk) = self.desk.as_mut() else {
                self.busy = false;
                return Err("Sync is off.".into());
            };
            match desk.seal_library(&packed, &self.slots) {
                Ok(planned) => planned,
                Err(error) => {
                    desk.rewind_generation(generation);
                    self.busy = false;
                    return Err(error.message().into());
                }
            }
        };
        let record = {
            let desk = self.desk.as_ref().ok_or("Sync is off.")?;
            desk.library_record().map_err(|e| e.message().to_string())?
        };
        let objects = objects_json(&planned.objects);
        let drop = drop_json(&planned.drop_ids);
        let previous_revision = self.revision;
        match self.publish_record(&record, &objects, &drop) {
            Ok(reply) => {
                self.slots = planned.slots;
                self.note_written_objects(&reply);
                self.busy = false;
                if let Err(error) = self.save_secret() {
                    self.revision = previous_revision;
                    return Err(error);
                }
                self.remember_base();
                self.dirty = false;
                self.offline = false;
                self.error.clear();
                if !self.save_book() {
                    self.revision = previous_revision;
                    return Err(self.error.clone());
                }
                let _ = fs::remove_file(self.dir.join("sync").join("outbox.bin"));
                Ok(())
            }
            Err(error) => {
                self.busy = false;
                if let Some(desk) = self.desk.as_mut() {
                    desk.rewind_generation(generation);
                }
                if self.note_missed_copy(&error) {
                    return Err(self.error.clone());
                }
                if retry && error.contains("out of date") {
                    self.pull(true)?;
                    self.dirty = true;
                    return self.push_attempt(false);
                }
                if error.starts_with("Offline") {
                    self.offline = true;
                    let _ = fs::create_dir_all(self.dir.join("sync"));
                    let _ = fs::write(self.dir.join("sync").join("outbox.bin"), &record);
                    self.save_book();
                    self.mark("offline");
                } else {
                    self.error = error.clone();
                }
                Err(error)
            }
        }
    }

    fn publish_record(
        &mut self,
        record: &[u8],
        objects: &[Value],
        drop: &[Value],
    ) -> Result<Value, String> {
        let account = self.account.clone();
        let path = format!("/v1/mailboxes/{account}");
        let body = json!({
            "revision": self.revision,
            "record": wire::b64(record),
            "objects": objects,
            "drop": drop,
        });
        let desk = self.desk.as_ref().ok_or("Sync is off.")?;
        let reply = self.client.signed(
            desk,
            "PUT",
            &path,
            Some(body),
            &[("If-Match", format!("\"{}\"", self.revision))],
        )?;
        self.revision = reply
            .json
            .get("revision")
            .and_then(Value::as_u64)
            .filter(|revision| *revision > self.revision)
            .ok_or(COPY_UNREADABLE)?;
        self.last_exchange = Some(Instant::now());
        Ok(reply.json)
    }

    fn seal_and_publish_approval(&mut self, chain: &[u8], wrap: &[u8]) -> Result<(), String> {
        self.ensure_pass()?;
        let packed = self.packed_bytes()?;
        let planned = {
            let desk = self.desk.as_mut().ok_or("Sync is off.")?;
            desk.seal_library(&packed, &self.slots)
                .map_err(|e| e.message().to_string())?
        };
        let record = {
            let desk = self.desk.as_ref().ok_or("Sync is off.")?;
            desk.library_record().map_err(|e| e.message().to_string())?
        };
        let account = self.account.clone();
        let id = self.pending_id.clone();
        let path = format!("/v1/mailboxes/{account}/requests/{id}");
        let body = json!({
            "chain": wire::b64(chain),
            "wrap": wire::b64(wrap),
            "record": wire::b64(&record),
            "revision": self.revision,
            "objects": objects_json(&planned.objects),
            "drop": drop_json(&planned.drop_ids),
        });
        let desk = self.desk.as_ref().ok_or("Sync is off.")?;
        let reply = self.client.signed(
            desk,
            "POST",
            &path,
            Some(body),
            &[("If-Match", format!("\"{}\"", self.revision))],
        )?;
        self.approval_sent = true;
        self.last_exchange = Some(Instant::now());
        self.save_book();
        self.slots = planned.slots;
        self.revision = reply
            .json
            .get("revision")
            .and_then(Value::as_u64)
            .unwrap_or(self.revision);
        self.note_written_objects(&reply.json);
        self.remember_base();
        // The approval is already on the relay. A failed key write retries the
        // write only, so the same yes is not sent twice.
        if let Err(error) = self.save_secret() {
            if self.screen != Screen::PassSet
                && self.screen != Screen::PassEnter
                && self.screen != Screen::Keyring
            {
                self.screen = Screen::Home;
                self.error =
                    "The approval was sent. The key on this computer still needs to be saved."
                        .into();
            }
            return Err(if self.error.is_empty() {
                error
            } else {
                self.error.clone()
            });
        }
        self.approval_sent = false;
        self.save_book();
        Ok(())
    }

    fn fetch_mailbox(&mut self) -> Result<wire::Reply, String> {
        self.read_mailbox(&[])
    }

    fn read_mailbox(&mut self, headers: &[(&str, String)]) -> Result<wire::Reply, String> {
        let account = self.account.clone();
        let path = format!("/v1/mailboxes/{account}");
        let desk = self.desk.as_ref().ok_or("Sync is off.")?;
        self.client.signed(desk, "GET", &path, None, headers)
    }

    fn fetch_objects(&mut self, ids: &[[u8; 16]]) -> Result<Vec<Incoming>, String> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let account = self.account.clone();
        let path = format!("/v1/mailboxes/{account}/objects");
        let id_list: Vec<_> = ids.iter().map(|id| desk::hex(id)).collect();
        let desk = self.desk.as_ref().ok_or("Sync is off.")?;
        let reply =
            self.client
                .signed(desk, "POST", &path, Some(json!({ "ids": id_list })), &[])?;
        let mut out = Vec::new();
        for row in reply
            .json
            .get("objects")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            out.push(Incoming {
                id: wire::hex_id(row.get("id").and_then(Value::as_str).unwrap_or(""))?,
                revision: row.get("revision").and_then(Value::as_u64).unwrap_or(0),
                body: wire::unb64(row.get("body").and_then(Value::as_str).unwrap_or(""))?,
            });
        }
        Ok(out)
    }

    /// The server says "No pages for that yet" both when the mailbox is missing
    /// and when this device does not authenticate. That reply does not remove
    /// this computer. The pages stay, the pill says the copy could not be read,
    /// and Sync stays open. A real removal is a record whose list leaves this
    /// computer out.
    fn note_missed_copy(&mut self, error: &str) -> bool {
        if !self.member || error != "No pages for that yet." {
            return false;
        }
        self.busy = false;
        self.error = COPY_MISSED.into();
        true
    }

    /// A pause written by an older build, while this computer is still on its
    /// own list, was a missed read. Resume. A list that no longer includes
    /// this computer stays paused, and Sync still opens.
    fn restore_false_pause(&mut self) {
        if !self.removed {
            return;
        }
        if self.desk.as_ref().is_some_and(Desk::member) {
            self.removed = false;
            self.member = true;
            self.on = true;
            self.save_book();
            return;
        }
        self.member = false;
        if self.desk.is_some() {
            self.on = true;
        }
    }

    fn mark_removed(&mut self) {
        self.removed = true;
        self.member = false;
        self.busy = false;
        self.error.clear();
        self.screen = Screen::Removed;
        self.save_book();
    }

    fn pull_if_newer(&mut self) -> Result<(), String> {
        self.pull(false)
    }

    fn pull(&mut self, force: bool) -> Result<(), String> {
        let conditional = (!force && self.revision > 0)
            .then(|| ("If-None-Match", format!("\"{}\"", self.revision)));
        let mailbox = match self.read_mailbox(conditional.as_slice()) {
            Ok(mailbox) => mailbox,
            Err(error) => {
                if self.note_missed_copy(&error) {
                    return Ok(());
                }
                self.offline = error.starts_with("Offline");
                if !self.offline {
                    self.error = error.clone();
                }
                return Err(error);
            }
        };
        self.offline = false;
        self.error.clear();
        if mailbox.json.is_null() && conditional.is_some() {
            self.last_exchange = Some(Instant::now());
            return Ok(());
        }
        let revision = mailbox
            .json
            .get("revision")
            .and_then(Value::as_u64)
            .ok_or(COPY_UNREADABLE)?;
        if !force && revision == self.revision {
            self.last_exchange = Some(Instant::now());
            return Ok(());
        }
        let record = wire::unb64(
            mailbox
                .json
                .get("record")
                .and_then(Value::as_str)
                .unwrap_or(""),
        )?;
        let (_, want) = {
            let desk = self.desk.as_ref().ok_or("Sync is off.")?;
            desk.wanted_objects(&record, &self.slots)
                .map_err(|e| e.message().to_string())?
        };
        let incoming = self.fetch_objects(&want)?;
        let opened = {
            let desk = self.desk.as_mut().ok_or("Sync is off.")?;
            desk.open_library(&record, &incoming, &self.slots, &self.doc)
                .map_err(|e| e.message().to_string())?
        };
        self.member = opened.member;
        if !opened.member && !opened.replace {
            self.mark_removed();
            self.mark("off");
            return Ok(());
        }
        if opened.replace {
            self.slots = opened.slots;
            self.install_remote(&opened.packed, self.dirty_vs_base())?;
        }
        if opened.republish && self.member {
            self.dirty = true;
        }
        self.save_secret()?;
        let previous_revision = self.revision;
        self.revision = revision;
        if !self.save_book() {
            self.revision = previous_revision;
            return Err(self.error.clone());
        }
        self.last_exchange = Some(Instant::now());
        Ok(())
    }

    fn install_remote(&mut self, packed: &[u8], combine: bool) -> Result<(), String> {
        self.install_set(packed, combine, false)
    }

    /// The first copy of a set this computer is joining. The settings already
    /// syncing stay. This computer's own were never part of that set.
    fn install_joined(&mut self, packed: &[u8]) -> Result<(), String> {
        self.install_set(packed, true, true)
    }

    fn install_set(&mut self, packed: &[u8], combine: bool, joining: bool) -> Result<(), String> {
        let remote = PageSet::from_bytes(packed).map_err(|e| e.message().to_string())?;
        let local_pages = self.pages.clone();
        // Always a merge. A page that is only here stays in the result and is
        // published. The remote list does not replace this library.
        let local = self.page_set()?;
        let mut merged = if joining {
            local.join(remote.clone())
        } else {
            local.merge(remote.clone())
        };
        merged
            .meta
            .tombstones
            .retain(|tomb| !self.restoring.contains(&tomb.id));
        merged.pages.retain(|(id, text)| {
            !self.tombstones.iter().any(|tomb| &tomb.id == id)
                || !self
                    .bases
                    .iter()
                    .any(|(page, hash)| page == id && *hash == hash_text(text))
                || local_pages.iter().any(|(page, _)| page == id)
        });
        if combine {
            self.dirty = true;
        }
        // Missing is not a delete. A signed tombstone is. More than two of
        // those wait for a yes. A page that stays is published on the next save.
        let mut kept = pages_after(
            &local_pages,
            &merged.pages,
            &merged.meta.tombstones,
            &self.removal_declined,
        );
        let welcome = welcome_plan(&kept.pages, &merged.meta.tombstones);
        let mut welcome_park = Vec::new();
        if welcome.removed.len() > 2 {
            kept.held = true;
            for tomb in &welcome.tombstones {
                if !kept.asked.iter().any(|ask| ask.id == tomb.id) {
                    kept.asked.push(tomb.clone());
                }
                if !merged.meta.tombstones.iter().any(|have| have.id == tomb.id) {
                    merged.meta.tombstones.push(tomb.clone());
                }
            }
        } else if !welcome.removed.is_empty() {
            kept.pages = welcome.pages;
            for tomb in &welcome.tombstones {
                if let Some(row) = merged
                    .meta
                    .tombstones
                    .iter_mut()
                    .find(|have| have.id == tomb.id)
                {
                    if tomb.rev >= row.rev {
                        row.rev = tomb.rev;
                    }
                } else {
                    merged.meta.tombstones.push(tomb.clone());
                }
            }
            if let Ok(mut lib) = omacus_doc::Library::load(&merged.doc) {
                for (id, _) in &welcome.removed {
                    lib.remove_page(id);
                }
                merged.doc = lib.save();
            }
            welcome_park = welcome.removed;
            self.dirty = true;
        }
        let extras: Vec<(String, bool, String)> = kept
            .pages
            .iter()
            .filter(|(id, _)| !merged.pages.iter().any(|(page, _)| page == id))
            .map(|(id, text)| {
                let inside = self.meta_in_vault(id) && !self.locked.contains(id);
                (id.clone(), inside, text.clone())
            })
            .collect();
        let upload = local_pages.iter().any(|(id, _)| {
            !remote.pages.iter().any(|(page, _)| page == id)
                && kept.pages.iter().any(|(page, _)| page == id)
                && self.meta_in_vault(id)
                && !self.locked.contains(id)
        });
        // A held delete must not publish a copy that drops those tombstones.
        // The pages stay here until yes or no. Other missing pages still upload.
        let republish = upload || extras.iter().any(|(_, inside, _)| *inside);
        let locked_pages: Vec<_> = self
            .locked
            .iter()
            .filter_map(|id| self.pages.iter().find(|(page, _)| page == id).cloned())
            .collect();
        self.doc = merged.doc;
        self.pages = kept.pages;
        self.vault_name = if merged.meta.vault_name.is_empty() {
            self.vault_name.clone()
        } else {
            merged.meta.vault_name.clone()
        };
        self.name_rev = merged.meta.name_rev.max(self.name_rev);
        self.membership = merged.meta.membership.clone();
        self.absorb_labels(&merged.meta.devices);
        if kept.held {
            self.removal_ask = kept.asked.clone();
        } else {
            self.removal_ask.clear();
        }
        for tomb in &merged.meta.tombstones {
            if kept.held && !self.removal_ask.iter().any(|ask| ask.id == tomb.id) {
                continue;
            }
            if let Some(row) = self.tombstones.iter_mut().find(|have| have.id == tomb.id) {
                if tomb.rev >= row.rev {
                    row.rev = tomb.rev;
                }
            } else {
                self.tombstones.push(tomb.clone());
            }
        }
        self.tombstones.retain(|tomb| {
            if self.removal_ask.iter().any(|ask| ask.id == tomb.id) {
                return true;
            }
            !self.pages.iter().any(|(id, _)| id == &tomb.id)
        });
        if !extras.is_empty() || !self.tombstones.is_empty() {
            let mut lib =
                omacus_doc::Library::load(&self.doc).unwrap_or_else(|_| omacus_doc::Library::new());
            for tomb in &self.tombstones {
                if !self.pages.iter().any(|(id, _)| id == &tomb.id) {
                    lib.remove_page(&tomb.id);
                }
            }
            for (id, inside, text) in &extras {
                lib.reconcile(id, text, None);
                lib.note_written(id, text);
                self.set_member_flag(id, *inside);
            }
            self.doc = lib.save();
        }
        if republish {
            self.dirty = true;
        }
        for (id, text) in locked_pages {
            if kept.removed.iter().any(|(gone, _)| gone == &id) {
                continue;
            }
            if !self.pages.iter().any(|(page, _)| page == &id) {
                self.pages.push((id.clone(), text));
            }
            self.set_member_flag(&id, false);
        }
        if joining {
            self.notice_clash(&local_pages, &remote.pages);
        }
        if self.clash.is_none() && !self.dirty {
            self.remember_base();
        }
        self.write_pages()?;
        self.park_removed(&kept.removed)?;
        self.park_removed(&welcome_park)?;
        self.pending_present = omacus_doc::Library::load(&self.doc)
            .ok()
            .and_then(|lib| lib.vault_present());
        Ok(())
    }

    fn park_removed(&self, gone: &[(String, String)]) -> Result<(), String> {
        if gone.is_empty() {
            return Ok(());
        }
        let trash = self.dir.join("trash");
        fs::create_dir_all(&trash).map_err(|e| e.to_string())?;
        for (id, text) in gone {
            let dest = trash.join(format!("{id}.txt"));
            let page = self.dir.join("pages").join(format!("{id}.txt"));
            if let Err(error) = fs::rename(&page, &dest) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    return Err(error.to_string());
                }
                if !dest.is_file() {
                    write_atomic(&dest, text.as_bytes()).map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(())
    }

    fn notice_clash(&mut self, local: &[(String, String)], remote: &[(String, String)]) {
        self.clash = None;
        for (id, text) in local {
            let title = crate::sheets::heading_of(text);
            if title == "Untitled"
                || !self.meta_in_vault(id)
                || self.locked.contains(id)
                || remote.iter().any(|(other, _)| other == id)
                || self.page_text(id) != Some(text.as_str())
            {
                continue;
            }
            if remote.iter().any(|(other, body)| {
                self.page_text(other).is_some() && crate::sheets::heading_of(body) == title
            }) {
                self.clash = Some(Clash {
                    title,
                    local_id: id.clone(),
                });
                return;
            }
        }
    }

    fn page_set(&self) -> Result<PageSet, String> {
        let mut meta = SyncMeta {
            vault_name: self.vault_name.clone(),
            name_rev: self.name_rev,
            devices: Vec::new(),
            membership: self.membership.clone(),
            tombstones: self.tombstones.clone(),
        };
        if let Some(desk) = &self.desk {
            let id = self_id(desk);
            meta.devices.push(DeviceLabel {
                id,
                rev: self.self_rev,
                name: self.self_name.clone(),
            });
        }
        for row in self.devices_for_meta() {
            if !meta.devices.iter().any(|have| have.id == row.id) {
                meta.devices.push(row);
            }
        }
        Ok(PageSet {
            doc: self.doc.clone(),
            pages: self.pages.clone(),
            meta,
        })
    }

    fn packed_bytes(&self) -> Result<Vec<u8>, String> {
        let mut set = self.page_set()?;
        set.retain_vault();
        set.to_bytes().map_err(|e| e.message().to_string())
    }

    fn sync_membership_lines(&mut self) {
        for (id, _) in self.pages.clone() {
            if !self.membership.iter().any(|member| member.id == id) {
                let inside = !self.locked.contains(&id);
                self.membership.push(PageMember {
                    id,
                    rev: 1,
                    in_vault: inside,
                });
            }
        }
    }

    fn set_member_flag(&mut self, id: &str, inside: bool) {
        if let Some(row) = self.membership.iter_mut().find(|member| member.id == id) {
            row.rev = row.rev.saturating_add(1);
            row.in_vault = inside;
        } else {
            self.membership.push(PageMember {
                id: id.to_string(),
                rev: 1,
                in_vault: inside,
            });
        }
    }

    fn meta_in_vault(&self, id: &str) -> bool {
        self.membership
            .iter()
            .find(|member| member.id == id)
            .map(|member| member.in_vault)
            .unwrap_or(true)
    }

    fn dirty_vs_base(&self) -> bool {
        if self.dirty {
            return true;
        }
        for (id, text) in &self.pages {
            let hash = hash_text(text);
            match self.bases.iter().find(|(page, _)| page == id) {
                Some((_, base)) if base == &hash => {}
                Some(_) => return true,
                None if self.meta_in_vault(id) => return true,
                None => {}
            }
        }
        false
    }

    fn remember_base(&mut self) {
        self.restoring.clear();
        self.bases = self
            .pages
            .iter()
            .filter(|(id, _)| self.meta_in_vault(id))
            .map(|(id, text)| (id.clone(), hash_text(text)))
            .collect();
    }

    fn wipe_words(&mut self) {
        self.wrote = false;
        if let Some(words) = &mut self.words {
            for word in words.iter_mut() {
                word.zeroize();
            }
        }
        self.words = None;
        self.picks = [None, None, None];
        self.choices.clear();
    }

    fn save_secret(&mut self) -> Result<(), String> {
        #[cfg(test)]
        if self.fail_key_write {
            self.fail_key_write = false;
            return Err("The key on this computer still needs to be saved.".into());
        }
        self.ensure_pass()?;
        let Some(desk) = &self.desk else {
            return Ok(());
        };
        let device = desk.export_local().map_err(|e| e.message().to_string())?;
        let slots = serde_json::to_vec(&slots_value(&self.slots)).unwrap_or_default();
        let mut blob = Vec::new();
        let len = u32::try_from(device.len()).unwrap_or(u32::MAX);
        blob.extend_from_slice(&len.to_be_bytes());
        blob.extend_from_slice(&device);
        blob.extend_from_slice(&slots);
        let saved = if let Some(lock) = &self.pass_lock {
            keys::write_pass(&self.dir, &blob, lock)
        } else {
            keys::save(&self.dir, &blob)
        };
        match saved {
            Ok(()) => Ok(()),
            Err(error) if keys::wants_key_setup(&error) => {
                self.screen = Screen::Keyring;
                self.error.clear();
                Err(error)
            }
            Err(error) if error == "The key store took too long." => {
                self.screen = Screen::Keyring;
                self.error = "The key store took too long. Try again.".into();
                Err(self.error.clone())
            }
            Err(error) => Err(error),
        }
    }

    fn must_pass(&self) -> bool {
        self.without_keyring || keys::needs_passphrase(&self.dir)
    }

    fn ensure_pass(&mut self) -> Result<(), String> {
        if self.pass_lock.is_some() || !self.must_pass() {
            return Ok(());
        }
        if keys::has_pass_file(&self.dir) {
            self.pass_locked = true;
            self.screen = Screen::PassEnter;
        } else {
            self.screen = Screen::PassSet;
        }
        Err("Enter a passphrase.".into())
    }

    fn install_device(&mut self, plain: Vec<u8>) -> Result<(), String> {
        let (device, slots) =
            split_blob(&plain).ok_or_else(|| "That copy could not be read.".to_string())?;
        let desk = Desk::import_local(&device).map_err(|e| e.message().to_string())?;
        self.account = desk.account_hex().unwrap_or_default();
        self.desk = Some(desk);
        self.slots = slots;
        self.on = !self.removed;
        if self.removed {
            self.member = false;
        }
        if self.leader.is_none() {
            self.leader = lock_leader(&self.dir);
        }
        self.restore_pending();
        self.pass_locked = false;
        self.screen = Screen::Closed;
        Ok(())
    }

    pub fn pass_buf(&mut self) -> &mut String {
        &mut self.pass_buf
    }

    pub fn pass_again(&mut self) -> &mut String {
        &mut self.pass_again
    }

    pub fn back_from_pass(&mut self) {
        self.pass_buf.zeroize();
        self.pass_again.zeroize();
        self.pass_buf.clear();
        self.pass_again.clear();
        self.error.clear();
        if self.pass_locked {
            self.screen = Screen::Closed;
        } else {
            self.screen = Screen::Intro;
        }
    }

    pub fn submit_pass(&mut self) -> Result<(), String> {
        self.error.clear();
        if self.screen == Screen::PassSet {
            if self.pass_buf.chars().count() < 8 {
                self.error = "Use at least 8 characters.".into();
                return Err(self.error.clone());
            }
            if self.pass_buf != self.pass_again {
                self.error = "Type the same passphrase again.".into();
                return Err(self.error.clone());
            }
            let lock = match keys::new_pass_lock(&self.pass_buf) {
                Ok(lock) => lock,
                Err(error) => {
                    self.error = error;
                    return Err(self.error.clone());
                }
            };
            self.pass_buf.zeroize();
            self.pass_again.zeroize();
            self.pass_buf.clear();
            self.pass_again.clear();
            self.pass_lock = Some(lock);
            if self.approval_sent {
                self.retry_key_write()?;
                return Ok(());
            }
            self.screen = Screen::Choice;
            self.mark("choice");
            return Ok(());
        }
        if self.pass_buf.is_empty() {
            self.error = "Enter a passphrase.".into();
            return Err(self.error.clone());
        }
        let password = std::mem::take(&mut self.pass_buf);
        match keys::open_pass(&self.dir, &password) {
            Ok((plain, lock)) => {
                let mut password = password;
                password.zeroize();
                self.pass_lock = Some(lock);
                self.install_device(plain)
            }
            Err(error) => {
                let mut password = password;
                password.zeroize();
                self.error = error;
                Err(self.error.clone())
            }
        }
    }

    fn save_book(&mut self) -> bool {
        if self.frozen {
            return false;
        }
        let book = Book {
            account: self.account.clone(),
            revision: self.revision,
            vault_name: self.vault_name.clone(),
            name_rev: self.name_rev,
            self_name: self.self_name.clone(),
            self_rev: self.self_rev,
            member: self.member,
            removed: self.removed,
            devices: self.labels.clone(),
            pending: self.dirty,
            restoring: self.restoring.clone(),
            membership: self
                .membership
                .iter()
                .map(|member| BookMember {
                    id: member.id.clone(),
                    rev: member.rev,
                    inside: member.in_vault,
                })
                .collect(),
            bases: self
                .bases
                .iter()
                .map(|(id, hash)| BookBase {
                    id: id.clone(),
                    hash: hash.clone(),
                })
                .collect(),
            seen: self.seen.clone(),
            tombstones: self
                .tombstones
                .iter()
                .map(|tomb| BookTomb {
                    id: tomb.id.clone(),
                    rev: tomb.rev,
                })
                .collect(),
            removal_declined: self
                .removal_declined
                .iter()
                .map(|tomb| BookTomb {
                    id: tomb.id.clone(),
                    rev: tomb.rev,
                })
                .collect(),
            approval_sent: self.approval_sent,
        };
        if let Ok(bytes) = serde_json::to_vec_pretty(&book)
            && fs::create_dir_all(self.dir.join("sync")).is_ok()
            && write_atomic(&self.dir.join("sync/book.json"), &bytes).is_ok()
        {
            return true;
        }
        self.error = "Could not save sync settings on this computer.".into();
        false
    }

    fn load_book(&mut self) {
        let Ok(bytes) = fs::read(self.dir.join("sync").join("book.json")) else {
            return;
        };
        let Ok(book) = serde_json::from_slice::<Book>(&bytes) else {
            return;
        };
        if self.account.is_empty() {
            self.account = book.account;
        }
        self.revision = book.revision;
        if !book.vault_name.is_empty() {
            self.vault_name = book.vault_name;
        }
        self.name_rev = book.name_rev;
        if !book.self_name.is_empty() {
            self.self_name = book.self_name;
        }
        self.self_rev = book.self_rev.max(1);
        self.member = book.member;
        self.removed = book.removed;
        self.dirty = book.pending && book.member;
        self.restoring = book.restoring;
        self.membership = book
            .membership
            .into_iter()
            .map(|member| PageMember {
                id: member.id,
                rev: member.rev,
                in_vault: member.inside,
            })
            .collect();
        self.bases = book
            .bases
            .into_iter()
            .map(|base| (base.id, base.hash))
            .collect();
        self.seen = book.seen;
        tidy_ids(&mut self.seen);
        self.labels = book.devices;
        self.tombstones = book
            .tombstones
            .into_iter()
            .map(|tomb| Tombstone {
                id: tomb.id,
                rev: tomb.rev,
            })
            .collect();
        self.approval_sent = book.approval_sent;
        self.removal_declined = book
            .removal_declined
            .into_iter()
            .map(|tomb| Tombstone {
                id: tomb.id,
                rev: tomb.rev,
            })
            .collect();
    }

    fn load_disk(&mut self) {
        if self.doc.is_empty()
            && let Ok(bytes) = fs::read(self.dir.join("library.automerge"))
        {
            self.doc = bytes;
        }
        let pages = self.dir.join("pages");
        let Ok(read) = fs::read_dir(&pages) else {
            return;
        };
        for entry in read.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("txt") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            if text.starts_with("OMACUS-LOCK") && !self.locked.contains(&id.to_string()) {
                self.locked.push(id.to_string());
            }
            if !self.pages.iter().any(|(page, _)| page == id) {
                self.pages.push((id.to_string(), text));
            }
        }
    }

    fn write_pages(&self) -> Result<(), String> {
        let dir = self.dir.join("pages");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for (id, text) in &self.pages {
            if self.locked.contains(id) {
                continue;
            }
            let path = dir.join(format!("{id}.txt"));
            if fs::read(&path).ok().as_deref() != Some(text.as_bytes()) {
                write_atomic(&path, text.as_bytes()).map_err(|e| e.to_string())?;
            }
        }
        write_atomic(&self.dir.join("library.automerge"), &self.doc).map_err(|e| e.to_string())
    }

    fn write_page(&self, id: &str, text: &str) {
        let dir = self.dir.join("pages");
        let _ = fs::create_dir_all(&dir);
        let _ = fs::write(dir.join(format!("{id}.txt")), text);
    }

    fn note_written_objects(&mut self, json: &Value) {
        let Some(rows) = json.get("objects").and_then(Value::as_array) else {
            return;
        };
        for row in rows {
            let id = row.get("id").and_then(Value::as_str).unwrap_or("");
            let rev = row.get("revision").and_then(Value::as_u64).unwrap_or(0);
            if let Some(slot) = self
                .slots
                .iter_mut()
                .find(|slot| desk::hex(&slot.object_id) == id)
            {
                slot.server_rev = rev;
            }
        }
    }

    fn device_name(&self, id: &str) -> Option<String> {
        self.labels
            .iter()
            .find(|row| row.id == id)
            .map(|row| row.name.clone())
            .or_else(|| {
                if self
                    .desk
                    .as_ref()
                    .is_some_and(|desk| desk::hex(&self_id(desk)) == id)
                {
                    Some(self.self_name.clone())
                } else {
                    None
                }
            })
    }

    fn absorb_labels(&mut self, devices: &[DeviceLabel]) {
        for device in devices {
            let id = desk::hex(&device.id);
            if let Some(row) = self.labels.iter_mut().find(|row| row.id == id) {
                if device.rev >= row.rev {
                    row.name = device.name.clone();
                    row.rev = device.rev;
                }
            } else {
                self.labels.push(BookDevice {
                    id,
                    name: device.name.clone(),
                    rev: device.rev,
                });
            }
        }
    }

    fn devices_for_meta(&self) -> Vec<DeviceLabel> {
        self.labels
            .iter()
            .filter_map(|row| {
                let id = wire::hex_id(&row.id).ok()?;
                Some(DeviceLabel {
                    id,
                    rev: row.rev,
                    name: row.name.clone(),
                })
            })
            .collect()
    }

    fn meta_device_mut(&mut self, id: &[u8; 16]) -> Option<&mut BookDevice> {
        let hex = desk::hex(id);
        if !self.labels.iter().any(|row| row.id == hex) {
            self.labels.push(BookDevice {
                id: hex.clone(),
                name: "Phone or computer".into(),
                rev: 1,
            });
        }
        self.labels.iter_mut().find(|row| row.id == hex)
    }

    pub fn active(&self) -> bool {
        self.on
    }

    pub fn wrote(&self) -> bool {
        self.wrote
    }

    pub fn access_buf(&mut self) -> &mut String {
        &mut self.access
    }

    pub fn join_buf(&mut self) -> &mut String {
        &mut self.join_code
    }

    pub fn phrase_buf(&mut self) -> &mut String {
        &mut self.phrase
    }

    pub fn name_buf(&mut self) -> &mut String {
        &mut self.self_name
    }

    pub fn rename_buf(&mut self) -> &mut String {
        &mut self.rename_text
    }

    pub fn move_pending(&self) -> Option<&MoveAsk> {
        self.move_ask.as_ref()
    }

    pub fn ask_set_move(&mut self, id: &str, title: &str, inside: bool) {
        self.move_ask = Some(MoveAsk {
            id: id.to_string(),
            title: title.to_string(),
            inside,
        });
        self.mark("set");
    }

    pub fn confirm_move(&mut self) -> Result<(), String> {
        let Some(ask) = self.move_ask.take() else {
            return Ok(());
        };
        self.set_in_set(&ask.id, ask.inside);
        self.announced = Some(ask);
        self.push()
    }

    pub fn take_announced(&mut self) -> Option<MoveAsk> {
        self.announced.take()
    }

    pub fn cancel_move(&mut self) {
        self.move_ask = None;
    }

    pub fn close_screen(&mut self) {
        self.screen = Screen::Closed;
    }

    #[cfg(all(test, target_os = "linux"))]
    pub fn testing_present(&mut self, present: String) {
        self.pending_present = Some(present);
    }

    /// Chip timing, without waiting. `ago` is how long the save has already been running.
    #[cfg(test)]
    pub fn testing_busy(&mut self, ago: Duration) {
        self.on = true;
        self.member = true;
        self.screen = Screen::Closed;
        self.busy = true;
        self.saving_since = Some(Instant::now() - ago);
    }

    #[cfg(test)]
    pub fn fail_next_key_write(&mut self) {
        self.fail_key_write = true;
    }

    #[cfg(test)]
    pub fn sent_count(&self) -> usize {
        self.client.sent.len()
    }

    #[cfg(test)]
    pub fn approval_waiting(&self) -> bool {
        self.approval_sent
    }
}

#[derive(Serialize, Deserialize, Default)]
struct Book {
    account: String,
    revision: u64,
    #[serde(default)]
    pending: bool,
    #[serde(default)]
    restoring: Vec<String>,
    #[serde(default)]
    vault_name: String,
    #[serde(default)]
    name_rev: u64,
    #[serde(default)]
    self_name: String,
    #[serde(default)]
    self_rev: u64,
    #[serde(default)]
    member: bool,
    #[serde(default)]
    removed: bool,
    #[serde(default)]
    devices: Vec<BookDevice>,
    #[serde(default)]
    membership: Vec<BookMember>,
    #[serde(default)]
    bases: Vec<BookBase>,
    #[serde(default)]
    seen: Vec<String>,
    #[serde(default)]
    tombstones: Vec<BookTomb>,
    #[serde(default)]
    removal_declined: Vec<BookTomb>,
    #[serde(default)]
    approval_sent: bool,
}

#[derive(Clone, Serialize, Deserialize, Default)]
struct BookTomb {
    id: String,
    rev: u64,
}

#[derive(Clone, Serialize, Deserialize, Default)]
struct BookDevice {
    id: String,
    name: String,
    rev: u64,
}

#[derive(Serialize, Deserialize, Default)]
struct BookMember {
    id: String,
    rev: u64,
    inside: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct BookBase {
    id: String,
    hash: String,
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|at| at.as_secs())
        .unwrap_or(0)
}

pub fn guess_name() -> String {
    let os = match std::env::consts::OS {
        "macos" => "Mac",
        "windows" => "Windows",
        "linux" => "Linux",
        other => other,
    };
    format!("Omacus on {os}")
}

pub fn should_clear(current: &str, copied: &str) -> bool {
    !copied.is_empty() && current == copied
}

pub fn intro_lines() -> &'static [&'static str] {
    INTRO
}

fn numbered(words: &[String; 12]) -> String {
    words
        .iter()
        .enumerate()
        .map(|(i, word)| format!("{}. {word}", i + 1))
        .collect::<Vec<_>>()
        .join("\n")
}

fn sample_words() -> [String; 12] {
    [
        "harbor", "ferry", "oats", "bread", "cake", "pantry", "kept", "meadow", "lantern", "river",
        "cedar", "maple",
    ]
    .map(str::to_string)
}

fn random_index(count: usize) -> Result<usize, String> {
    let limit = 65536 - 65536 % count;
    loop {
        let value = usize::from(u16::from_le_bytes(random_bytes()?));
        if value < limit {
            return Ok(value % count);
        }
    }
}

fn word_check(
    words: &[String; 12],
    mut index: impl FnMut(usize) -> Result<usize, String>,
) -> Result<([u8; 3], Vec<Vec<String>>), String> {
    let mut positions: Vec<u8> = (1..=12).collect();
    let mut asks = [0; 3];
    for position in &mut asks {
        *position = positions.swap_remove(index(positions.len())?);
    }
    asks.sort_unstable();

    let decoys: Vec<_> = omacus_engine::sync_keys::recovery_words()
        .iter()
        .copied()
        .filter(|word| !words.iter().any(|have| have == word))
        .collect();
    let mut choices = Vec::new();
    for n in asks {
        let mut pool = decoys.clone();
        let mut options = Vec::new();
        for _ in 0..5 {
            options.push(pool.swap_remove(index(pool.len())?).to_string());
        }
        options.insert(index(6)?, words[usize::from(n - 1)].clone());
        choices.push(options);
    }
    Ok((asks, choices))
}

#[test]
fn recovery_check_varies_positions_and_correct_choice_slots() {
    let words = sample_words();
    let (first, early) = word_check(&words, |_| Ok(0)).unwrap();
    let (last, late) = word_check(&words, |count| Ok(count - 1)).unwrap();
    assert_eq!(first, [1, 11, 12]);
    assert_eq!(last, [10, 11, 12]);
    for (positions, choices, slot) in [(first, early, 0), (last, late, 5)] {
        for (n, choices) in positions.into_iter().zip(choices) {
            assert_eq!(choices[slot], words[usize::from(n - 1)]);
            assert_eq!(
                choices
                    .iter()
                    .collect::<std::collections::HashSet<_>>()
                    .len(),
                6
            );
            assert_eq!(
                choices.iter().filter(|word| words.contains(word)).count(),
                1
            );
        }
    }
}

struct KeptPages {
    pages: Vec<(String, String)>,
    removed: Vec<(String, String)>,
    held: bool,
    asked: Vec<Tombstone>,
}

fn pages_after(
    local: &[(String, String)],
    remote: &[(String, String)],
    tombstones: &[Tombstone],
    declined: &[Tombstone],
) -> KeptPages {
    let mut named = Vec::new();
    let mut asked = Vec::new();
    for tomb in tombstones {
        if declined
            .iter()
            .any(|row| row.id == tomb.id && row.rev >= tomb.rev)
        {
            continue;
        }
        if local.iter().any(|(id, _)| id == &tomb.id) && !named.iter().any(|id| id == &tomb.id) {
            named.push(tomb.id.clone());
            asked.push(tomb.clone());
        }
    }
    let held = omacus_engine::sync_objects::mass_delete(local.len(), named.len());
    let mut pages = remote.to_vec();
    let mut removed = Vec::new();
    for (id, text) in local {
        let doomed = named.iter().any(|tomb| tomb == id);
        if pages.iter().any(|(page, _)| page == id) {
            if !held && doomed {
                pages.retain(|(page, _)| page != id);
                removed.push((id.clone(), text.clone()));
            }
            continue;
        }
        if !held && doomed {
            removed.push((id.clone(), text.clone()));
            continue;
        }
        pages.push((id.clone(), text.clone()));
    }
    KeptPages {
        pages,
        removed,
        held,
        asked: if held { asked } else { Vec::new() },
    }
}

const WELCOME_TITLE: &str = "Welcome to Omacus";

struct WelcomePlan {
    pages: Vec<(String, String)>,
    removed: Vec<(String, String)>,
    tombstones: Vec<Tombstone>,
}

/// Identical Welcome to Omacus pages become one. The lower id stays.
/// A different text stays its own page.
fn welcome_plan(pages: &[(String, String)], tombstones: &[Tombstone]) -> WelcomePlan {
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for (index, (_, text)) in pages.iter().enumerate() {
        if crate::sheets::heading_of(text) != WELCOME_TITLE {
            continue;
        }
        if let Some((_, ids)) = groups.iter_mut().find(|(body, _)| body == text) {
            ids.push(index);
        } else {
            groups.push((text.clone(), vec![index]));
        }
    }
    let mut drop_at = Vec::new();
    for (_, indexes) in &groups {
        if indexes.len() < 2 {
            continue;
        }
        let mut ids: Vec<&str> = indexes
            .iter()
            .map(|index| pages[*index].0.as_str())
            .collect();
        ids.sort();
        for id in ids.into_iter().skip(1) {
            if let Some(index) = pages.iter().position(|(page, _)| page == id) {
                drop_at.push(index);
            }
        }
    }
    drop_at.sort_unstable();
    drop_at.dedup();
    let mut removed = Vec::new();
    let mut kept = Vec::new();
    for (index, row) in pages.iter().enumerate() {
        if drop_at.contains(&index) {
            removed.push(row.clone());
        } else {
            kept.push(row.clone());
        }
    }
    let mut tombstones = tombstones.to_vec();
    for (id, _) in &removed {
        let rev = tombstones
            .iter()
            .map(|tomb| tomb.rev)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        if let Some(row) = tombstones.iter_mut().find(|tomb| tomb.id == *id) {
            if rev > row.rev {
                row.rev = rev;
            }
        } else {
            tombstones.push(Tombstone {
                id: id.clone(),
                rev,
            });
        }
    }
    let new_tombs: Vec<Tombstone> = removed
        .iter()
        .filter_map(|(id, _)| tombstones.iter().find(|tomb| tomb.id == *id).cloned())
        .collect();
    WelcomePlan {
        pages: kept,
        removed,
        tombstones: new_tombs,
    }
}

pub fn removal_sentence(count: usize) -> String {
    let word = if count == 1 { "page" } else { "pages" };
    format!(
        "Another phone or computer removed {count} {word}. They are still here. Remove them here too, or keep them?"
    )
}

fn hash_text(text: &str) -> String {
    desk::hex(&omacus_engine::sync_objects::content_hash(text))
}

fn self_id(desk: &Desk) -> [u8; 16] {
    let bytes = desk.public_device();
    let mut id = [0u8; 16];
    id.copy_from_slice(&bytes[..16]);
    id
}

fn objects_json(objects: &[Outgoing]) -> Vec<Value> {
    objects
        .iter()
        .map(|object| {
            json!({
                "id": desk::hex(&object.id),
                "body": wire::b64(&object.body),
                "base": object.base,
            })
        })
        .collect()
}

fn drop_json(ids: &[[u8; 16]]) -> Vec<Value> {
    ids.iter().map(|id| Value::String(desk::hex(id))).collect()
}

fn slots_value(slots: &[Slot]) -> Value {
    Value::Array(
        slots
            .iter()
            .map(|slot| {
                json!({
                    "pageId": slot.page_id,
                    "objectId": desk::hex(&slot.object_id),
                    "hash": desk::hex(&slot.hash),
                    "key": wire::b64(&slot.content_key),
                    "vaultId": desk::hex(&slot.vault_id),
                    "revision": slot.revision,
                    "serverRev": slot.server_rev,
                    "doc": wire::b64(&slot.doc),
                })
            })
            .collect(),
    )
}

fn slots_from(value: &Value) -> Vec<Slot> {
    let Some(list) = value.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in list {
        let Ok(key) = wire::unb64(item.get("key").and_then(Value::as_str).unwrap_or("")) else {
            continue;
        };
        let Ok(key) = <[u8; 32]>::try_from(key.as_slice()) else {
            continue;
        };
        let Ok(object_id) =
            wire::hex_id(item.get("objectId").and_then(Value::as_str).unwrap_or(""))
        else {
            continue;
        };
        let hash = decode_hash(item.get("hash").and_then(Value::as_str).unwrap_or(""))
            .unwrap_or([0u8; 32]);
        let vault = decode_hash_16(item.get("vaultId").and_then(Value::as_str).unwrap_or(""))
            .unwrap_or([0u8; 16]);
        let doc =
            wire::unb64(item.get("doc").and_then(Value::as_str).unwrap_or("")).unwrap_or_default();
        out.push(Slot {
            page_id: item
                .get("pageId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            object_id,
            hash,
            content_key: key,
            vault_id: vault,
            revision: item.get("revision").and_then(Value::as_u64).unwrap_or(0),
            server_rev: item.get("serverRev").and_then(Value::as_u64).unwrap_or(0),
            doc,
        });
    }
    out
}

fn decode_hash(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (slot, chunk) in out.iter_mut().zip(text.as_bytes().chunks(2)) {
        let text = std::str::from_utf8(chunk).ok()?;
        *slot = u8::from_str_radix(text, 16).ok()?;
    }
    Some(out)
}

fn decode_hash_16(text: &str) -> Option<[u8; 16]> {
    wire::hex_id(text).ok()
}

fn split_blob(bytes: &[u8]) -> Option<(Vec<u8>, Vec<Slot>)> {
    if bytes.len() < 4 {
        return None;
    }
    let len = u32::from_be_bytes(bytes[..4].try_into().ok()?) as usize;
    if bytes.len() < 4 + len {
        return None;
    }
    let device = bytes[4..4 + len].to_vec();
    let slots = serde_json::from_slice(&bytes[4 + len..]).unwrap_or(Value::Null);
    Some((device, slots_from(&slots)))
}

fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    let mut buf = [0u8; N];
    getrandom::getrandom(&mut buf).map_err(|_| "Try again in a moment.".to_string())?;
    Ok(buf)
}

struct ClipHold {
    board: Option<ClipBoard>,
    secret: Option<String>,
    generation: u64,
}

enum ClipBoard {
    /// Kept alive so Linux still serves the text after `set_text` returns.
    Live(arboard::Clipboard),
    #[cfg(test)]
    Memory(String),
}

fn clip_hold() -> &'static Mutex<ClipHold> {
    static HOLD: OnceLock<Mutex<ClipHold>> = OnceLock::new();
    HOLD.get_or_init(|| {
        Mutex::new(ClipHold {
            board: None,
            secret: None,
            generation: 0,
        })
    })
}

fn open_board() -> Result<ClipBoard, String> {
    match arboard::Clipboard::new() {
        Ok(clip) => Ok(ClipBoard::Live(clip)),
        #[cfg(test)]
        Err(_) => Ok(ClipBoard::Memory(String::new())),
        #[cfg(not(test))]
        Err(error) => Err(error.to_string()),
    }
}

fn publish_live(clip: &mut arboard::Clipboard, text: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        use arboard::SetExtLinux;
        clip.set()
            .exclude_from_history()
            .text(text.to_string())
            .map_err(|error| error.to_string())
    }
    #[cfg(not(target_os = "linux"))]
    {
        clip.set_text(text.to_string())
            .map_err(|error| error.to_string())
    }
}

fn publish(board: &mut ClipBoard, text: &str) -> Result<(), String> {
    match board {
        ClipBoard::Live(clip) => publish_live(clip, text),
        #[cfg(test)]
        ClipBoard::Memory(slot) => {
            slot.clear();
            slot.push_str(text);
            Ok(())
        }
    }
}

fn read_board(board: &mut ClipBoard) -> Result<String, String> {
    match board {
        ClipBoard::Live(clip) => clip.get_text().map_err(|error| error.to_string()),
        #[cfg(test)]
        ClipBoard::Memory(slot) => Ok(slot.clone()),
    }
}

fn clear_board(board: &mut ClipBoard) -> Result<(), String> {
    match board {
        ClipBoard::Live(clip) => clip.clear().map_err(|error| error.to_string()),
        #[cfg(test)]
        ClipBoard::Memory(slot) => {
            slot.zeroize();
            Ok(())
        }
    }
}

fn copy_secret(text: &str, miss: &str) -> Result<String, String> {
    let mut hold = clip_hold().lock().map_err(|_| miss.to_string())?;
    if hold.board.is_none() {
        hold.board = Some(open_board().map_err(|_| miss.to_string())?);
    }
    let board = hold.board.as_mut().ok_or_else(|| miss.to_string())?;
    publish(board, text).map_err(|_| miss.to_string())?;
    if let Some(mut previous) = hold.secret.replace(text.to_string()) {
        previous.zeroize();
    }
    hold.generation = hold.generation.wrapping_add(1);
    let generation = hold.generation;
    drop(hold);
    arm_clear(generation);
    Ok(text.to_string())
}

fn clear_generation(generation: u64) -> bool {
    let Ok(mut hold) = clip_hold().lock() else {
        return false;
    };
    if hold.generation != generation {
        return false;
    }
    let Some(mut secret) = hold.secret.take() else {
        return false;
    };
    let matches = hold
        .board
        .as_mut()
        .and_then(|board| read_board(board).ok())
        .is_some_and(|current| should_clear(&current, &secret));
    if matches && let Some(board) = hold.board.as_mut() {
        let _ = clear_board(board);
    }
    secret.zeroize();
    matches
}

/// Clear a copied secret if the 60 second timer has not run yet, then drop the
/// clipboard. Linux only keeps the text while this process still serves it.
pub fn release_clipboard() {
    let generation = clip_hold().lock().map(|hold| hold.generation).unwrap_or(0);
    let _ = clear_generation(generation);
    if let Ok(mut hold) = clip_hold().lock() {
        hold.board = None;
        if let Some(mut secret) = hold.secret.take() {
            secret.zeroize();
        }
    }
}

#[cfg(not(test))]
fn arm_clear(generation: u64) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(CLIPBOARD_SECS));
        let _ = clear_generation(generation);
    });
}

#[cfg(test)]
fn arm_clear(_generation: u64) {}

#[cfg(test)]
fn clipboard_text() -> String {
    let Ok(mut hold) = clip_hold().lock() else {
        return String::new();
    };
    hold.board
        .as_mut()
        .and_then(|board| read_board(board).ok())
        .unwrap_or_default()
}

#[cfg(test)]
fn overwrite_clipboard(text: &str) {
    let Ok(mut hold) = clip_hold().lock() else {
        return;
    };
    if let Some(board) = hold.board.as_mut() {
        let _ = publish(board, text);
    }
}

fn deliver_print(words: &str) -> Result<PrintJob, String> {
    let job = PrintJob { path: None };
    if cfg!(test) || std::env::var("OMACUS_SYNC_PRINT").ok().as_deref() == Some("off") {
        let _ = words;
        return Ok(job);
    }
    pipe_print(words).map_err(|_| "Print didn't work. Write the words down.".to_string())?;
    Ok(job)
}

fn pipe_print(words: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut child = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", "Out-Printer"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(words.as_bytes())
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let mut child = std::process::Command::new("lp")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(words.as_bytes())
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

fn account_id(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (slot, chunk) in out.iter_mut().zip(text.as_bytes().chunks(2)) {
        let text = std::str::from_utf8(chunk).ok()?;
        *slot = u8::from_str_radix(text, 16).ok()?;
    }
    Some(out)
}

fn lock_leader(dir: &Path) -> Option<File> {
    let path = dir.join("sync").join("leader.lock");
    fs::create_dir_all(path.parent()?).ok()?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .read(true)
        .open(path)
        .ok()?;
    if lock_exclusive(&file) {
        Some(file)
    } else {
        None
    }
}

fn lock_exclusive(file: &File) -> bool {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0 }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx,
        };
        use windows_sys::Win32::System::IO::OVERLAPPED;
        let mut overlapped = OVERLAPPED::default();
        unsafe {
            LockFileEx(
                file.as_raw_handle() as _,
                LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                0,
                1,
                0,
                &mut overlapped,
            ) != 0
        }
    }
}

#[cfg(test)]
mod clip_tests {
    use super::*;

    #[test]
    fn a_copy_stays_after_the_call_and_quitting_clears_it() {
        let text = "harbor words stay";
        assert_eq!(copy_secret(text, "miss").unwrap(), text);
        assert_eq!(clipboard_text(), text);
        let generation = clip_hold().lock().unwrap().generation;
        assert!(clear_generation(generation));
        assert!(clipboard_text().is_empty());

        assert_eq!(copy_secret(text, "miss").unwrap(), text);
        overwrite_clipboard("typed over");
        let generation = clip_hold().lock().unwrap().generation;
        assert!(!clear_generation(generation));
        assert_eq!(clipboard_text(), "typed over");
        release_clipboard();
        assert!(clipboard_text().is_empty());
    }
}

#[cfg(test)]
mod list_note_tests {
    use super::*;

    #[test]
    fn invalid_recovery_stays_on_the_form_before_any_page_choice() {
        let mut session = Session::blank(PathBuf::new(), "http://127.0.0.1:9");
        session.pages.push(("lunch".into(), "Lunch\n8".into()));
        session.choose_recover();
        session.choose_setup_pages(Work::Recover);
        assert_eq!(session.screen, Screen::Recover);
        assert!(!session.error.is_empty());
        assert!(session.take_pending().is_none());
    }

    #[test]
    fn cancel_during_a_join_poll_does_not_open_the_arriving_match() {
        let mut session = Session::blank(PathBuf::new(), "http://127.0.0.1:9");
        session.screen = Screen::Waiting;
        let mut shell = session.display_shell(&Work::Poll);
        shell.choose_join();
        session.screen = Screen::Match;
        shell.resume(session);
        assert_eq!(shell.screen, Screen::Join);
        assert!(shell.join_buf().is_empty());
    }

    #[test]
    fn setup_keeps_the_chosen_route_through_key_setup() {
        for route in [Screen::Start, Screen::Join, Screen::Recover] {
            let dir = tempfile::tempdir().unwrap();
            let mut session = Session::blank(dir.path().into(), "http://127.0.0.1:9");
            session.testing_needs_key_setup();
            session.start_setup(route);
            let work = session.take_pending().unwrap();
            session.run_work(work);
            assert_eq!(session.screen, Screen::Keyring);
            session.run_work(Work::PrepareKeyring);
            assert_eq!(session.screen, route);
            session.error = "Try again".into();
            session.go_back();
            assert_eq!(session.screen, Screen::Intro);
            assert!(session.error.is_empty());
        }
    }

    #[test]
    fn new_words_need_a_new_acknowledgment_and_print_can_be_canceled() {
        let mut session = Session::blank(PathBuf::new(), "http://127.0.0.1:9");
        session.choose_first();
        session.set_wrote(true);
        session.screen = Screen::PrintWords;
        session.go_back();
        assert_eq!(session.screen, Screen::Words);
        assert!(session.wrote());
        session.choose_first();
        session.go_check();
        assert!(!session.wrote());
        assert_eq!(session.screen, Screen::Start);
    }

    #[test]
    fn device_actions_follow_ids_through_a_refresh() {
        let mut session = Session::blank(PathBuf::new(), "http://127.0.0.1:9");
        session.preview("home");
        let rows = session.devices();
        let here = rows.iter().find(|row| row.here).unwrap();
        let other = rows.iter().find(|row| !row.here).unwrap();
        session.ask_remove(&here.id);
        assert_eq!(session.screen, Screen::Home);
        session.begin_rename(&other.id);
        let mut shell = session.display_shell(&Work::Poll);
        assert_eq!(shell.devices().len(), 2);
        *shell.rename_buf() = "Kitchen desk".into();
        session.display_devices.reverse();
        shell.resume(session);
        assert_eq!(shell.rename_buf(), "Kitchen desk");
        assert_eq!(shell.removing(), other.id);
        shell.display_devices.retain(|row| row.here);
        assert!(shell.save_rename("Kitchen desk").is_err());
        shell.go_back();
        shell.ask_remove(&other.id);
        assert_eq!(shell.screen, Screen::Home);
    }

    #[test]
    fn a_same_name_prompt_never_targets_one_of_two_remote_pages() {
        let mut session = Session::blank(PathBuf::new(), "http://127.0.0.1:9");
        let remote = vec![
            ("one".into(), "Supplies\n23".into()),
            ("two".into(), "Supplies\n14".into()),
        ];
        session.pages = remote.clone();
        session.notice_clash(&[], &remote);
        assert!(session.clash().is_none());
        let local = vec![("here".into(), "Supplies\n9".into())];
        session.pages.extend(local.clone());
        session.set_member_flag("here", true);
        session.notice_clash(&local, &remote);
        assert_eq!(session.clash().unwrap().local_id, "here");
        session.set_member_flag("here", false);
        session.notice_clash(&local, &remote);
        assert!(session.clash().is_none());
    }

    #[test]
    fn the_first_list_is_quiet_and_a_later_change_is_not() {
        assert!(!list_ids_changed(&[], &["a".into()]));
        assert!(!list_ids_changed(
            &["b".into(), "a".into()],
            &["a".into(), "b".into()]
        ));
        assert!(list_ids_changed(&["a".into()], &["a".into(), "b".into()]));
        assert!(list_ids_changed(&["a".into(), "b".into()], &["a".into()]));
    }

    #[test]
    fn list_changed_replaces_synced_and_yields_to_offline() {
        let dir = std::env::temp_dir().join(format!("omacus-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::blank(dir.clone(), "http://127.0.0.1:9");
        session.on = true;
        session.member = true;
        session.set_socket_live(true);
        assert_eq!(session.chip(Instant::now()), Chip::Live);
        session.list_note = true;
        assert_eq!(session.chip(Instant::now()), Chip::ListChanged);
        assert_eq!(session.list_note_text(), LIST_NOTE);
        session.offline = true;
        assert_eq!(session.chip(Instant::now()), Chip::Offline);
        session.offline = false;
        session.error = "Not saved".into();
        session.screen = Screen::Closed;
        assert_eq!(session.chip(Instant::now()), Chip::NotSaved);
        session.error.clear();
        session.pending_id = "wait".into();
        assert_eq!(session.chip(Instant::now()), Chip::Waiting);
        session.pending_id.clear();
        session.set_socket_live(true);
        session.ack_list();
        assert_eq!(session.chip(Instant::now()), Chip::Live);
        assert!(session.list_note_text().is_empty());
        session.set_socket_live(false);
        assert_eq!(session.chip(Instant::now()), Chip::Syncing);
        assert_eq!(
            crate::sync::poll_gap_ms(false, false, session.socket_live()),
            2_000
        );
        session.offline = true;
        assert_eq!(session.chip(Instant::now()), Chip::Offline);
        session.offline = false;
        session.set_socket_live(true);
        session.list_note = true;
        session.screen = Screen::Closed;
        session.poll().unwrap();
        assert!(session.list_note, "noting the list stopped sync");
        assert_eq!(session.chip(Instant::now()), Chip::ListChanged);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missed_copy_does_not_pause_or_hide_sync() {
        let dir = std::env::temp_dir().join(format!("omacus-miss-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::blank(dir.clone(), "http://127.0.0.1:9");
        session.on = true;
        session.member = true;
        session.screen = Screen::Home;
        assert!(session.note_missed_copy("No pages for that yet."));
        assert!(!session.paused());
        assert!(session.member);
        assert_eq!(session.error, COPY_MISSED);
        assert_eq!(session.chip(Instant::now()), Chip::NotSaved);
        assert_eq!(session.chip_hint(Instant::now()), COPY_MISSED);
        assert!(session.entry_visible());
        assert_eq!(session.entry_label(), "Sync");
        assert!(!session.note_missed_copy("Couldn't sync."));
        session.error = COPY_UNREADABLE.into();
        assert_eq!(session.copy_note(), COPY_NOTE);
        session.screen = Screen::Approve;
        assert_eq!(session.copy_note(), REQUEST_UNREADABLE);
        assert!(!session.request_readable());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pairing_with_existing_pages_waits_for_a_choice() {
        let mut session = Session::blank(std::env::temp_dir(), "http://127.0.0.1:9");
        session.screen = Screen::Match;
        session.pages.push(("trip".into(), "Trip Budget".into()));
        session.choose_setup_pages(Work::AcceptMatch);
        assert_eq!(session.screen, Screen::PagesHere);
        assert!(session.take_pending().is_none());
        session.back_from_pages();
        assert_eq!(session.screen, Screen::Match);
        session.pages.clear();
        session.choose_setup_pages(Work::AcceptMatch);
        assert!(matches!(session.take_pending(), Some(Work::AcceptMatch)));
    }

    #[test]
    fn a_pause_still_opens_sync_and_a_false_pause_resumes() {
        let dir = std::env::temp_dir().join(format!("omacus-paused-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::blank(dir.clone(), "http://127.0.0.1:9");
        session.on = true;
        session.member = true;
        session.mark_removed();
        assert!(session.paused());
        assert!(session.on, "pausing must leave the sidebar entry in place");
        session.on = false;
        assert!(session.entry_visible());
        assert_eq!(session.entry_label(), "Sync");
        session.on = true;
        assert!(session.entry_visible());
        assert_eq!(session.entry_label(), "Sync");
        assert_eq!(session.chip(Instant::now()), Chip::Paused);
        assert!(
            session
                .chip_hint(Instant::now())
                .contains("not on the list")
        );
        assert!(
            session
                .chip_hint(Instant::now())
                .to_lowercase()
                .contains("join again")
        );
        session.screen = Screen::Closed;
        session.open_from_status(Instant::now());
        assert_eq!(session.screen, Screen::Removed);
        session.screen = Screen::Home;
        session.open_from_status(Instant::now());
        assert_eq!(session.screen, Screen::Removed);
        session.removed = false;
        session.member = true;
        session.on = true;
        session.screen = Screen::Home;
        session.error = "Not saved".into();
        session.open_from_status(Instant::now());
        assert_eq!(
            session.screen,
            Screen::Home,
            "a status tap leaves the open sync screen where it is"
        );
        session.screen = Screen::Closed;
        session.open_from_status(Instant::now());
        assert_eq!(session.screen, Screen::Home);
        session.error.clear();
        session.mark_removed();
        for chip in [
            Chip::Live,
            Chip::Syncing,
            Chip::Offline,
            Chip::Paused,
            Chip::NotSaved,
            Chip::Waiting,
            Chip::ListChanged,
        ] {
            assert!(chip.label().is_some());
        }
        let _ = std::fs::remove_dir_all(&dir);

        let kept = std::env::temp_dir().join(format!("omacus-resume-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&kept);
        std::fs::create_dir_all(kept.join("sync")).unwrap();
        let mut desk = Desk::start_new().unwrap();
        let words = desk.words().unwrap();
        let picks: Vec<(u8, &str)> = omacus_sync_web::desk::CONFIRM_AT
            .into_iter()
            .map(|n| (n, words[n as usize - 1]))
            .collect();
        desk.confirm_saved(&picks).unwrap();
        assert!(desk.member());
        let device = desk.export_local().unwrap();
        let mut blob = Vec::new();
        blob.extend_from_slice(&u32::try_from(device.len()).unwrap().to_be_bytes());
        blob.extend_from_slice(&device);
        keys::save(&kept, &blob).unwrap();
        std::fs::write(
            kept.join("sync").join("book.json"),
            r#"{"account":"","revision":1,"removed":true,"member":false}"#,
        )
        .unwrap();
        let mut deferred = Session::blank(kept.clone(), "http://127.0.0.1:9");
        deferred.defer_load = true;
        deferred.load_book();
        assert!(deferred.claim_deferred_load());
        deferred.run_work(Work::LoadKey);
        assert!(deferred.active());
        assert!(!deferred.paused());
        assert_eq!(deferred.entry_label(), "Sync");
        drop(deferred);

        let resumed = Session::open(kept.clone(), "http://127.0.0.1:9");
        assert!(
            !resumed.paused(),
            "a computer still on its own list resumes"
        );
        assert!(resumed.entry_visible());
        assert_eq!(resumed.entry_label(), "Sync");
        assert_eq!(resumed.chip(Instant::now()), Chip::Syncing);
        let book = std::fs::read_to_string(kept.join("sync").join("book.json")).unwrap();
        assert!(!book.contains("\"removed\": true"));
        let _ = std::fs::remove_dir_all(kept);
    }

    /// Sync was on, and the saved key would not open after an update. Sync
    /// must not offer setup, which would replace that key, and Try again
    /// opens it once it reads.
    #[test]
    fn a_saved_key_that_does_not_open_offers_try_again_not_setup() {
        let dir = std::env::temp_dir().join(format!("omacus-unread-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sync")).unwrap();
        std::fs::write(
            dir.join("sync").join("book.json"),
            r#"{"account":"","revision":40,"removed":false,"member":true}"#,
        )
        .unwrap();
        // A pointer this build cannot open.
        std::fs::write(keys::path(&dir), b"OMACUS-LOCAL/1\nkeychain\n").unwrap();
        let mut session = Session::blank(dir.clone(), "http://127.0.0.1:9");
        session.defer_load = true;
        session.load_book();
        assert!(session.claim_deferred_load());
        session.run_work(Work::LoadKey);
        assert!(!session.active());
        assert_eq!(session.screen, Screen::KeyUnread);
        assert!(!session.error.is_empty());
        session.not_now();
        assert_eq!(session.entry_label(), "Sync");
        session.open_entry();
        assert_eq!(session.screen, Screen::KeyUnread, "Sync offered setup");
        assert!(!session.error.is_empty(), "the reason was hidden");
        let book = std::fs::read_to_string(dir.join("sync").join("book.json")).unwrap();
        let book: Value = serde_json::from_str(&book).unwrap();
        assert_eq!(book["member"], true);

        // The key store answers again. Try again turns sync back on.
        let mut desk = Desk::start_new().unwrap();
        let words = desk.words().unwrap();
        let picks: Vec<(u8, &str)> = omacus_sync_web::desk::CONFIRM_AT
            .into_iter()
            .map(|n| (n, words[n as usize - 1]))
            .collect();
        desk.confirm_saved(&picks).unwrap();
        let device = desk.export_local().unwrap();
        let mut blob = u32::try_from(device.len()).unwrap().to_be_bytes().to_vec();
        blob.extend_from_slice(&device);
        // The page list after the device key was cut short. It is a cache.
        blob.extend_from_slice(br#"[{"key":"AAAA","objec"#);
        keys::save(&dir, &blob).unwrap();
        session.ask(Work::LoadKey);
        let work = session.take_pending().unwrap();
        session.run_work(work);
        assert!(session.active());
        assert_eq!(session.entry_label(), "Sync");
        session.open_entry();
        assert_ne!(session.screen, Screen::KeyUnread);
        assert_ne!(session.screen, Screen::Intro);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn approval_over_the_byte_limit_keeps_the_checkpoint_and_skips_publication() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::blank(dir.path().to_owned(), "http://127.0.0.1:9");
        session.leader = lock_leader(&session.dir);
        let mut desk = Desk::start_new().unwrap();
        let words = desk.words().unwrap();
        let picks: Vec<_> = desk::CONFIRM_AT
            .into_iter()
            .map(|n| (n, words[n as usize - 1]))
            .collect();
        desk.confirm_saved(&picks).unwrap();
        for _ in 3..=38 {
            desk.approve_new(&Desk::start_join().unwrap().public_device())
                .unwrap();
        }
        let file = desk.export_local().unwrap();
        session.desk = Some(desk);
        session.pending_id = "harbor".into();
        session.pending_name = "Kitchen".into();
        session.pending_device = Desk::start_join().unwrap().public_device();
        assert_eq!(
            session.approve().unwrap_err(),
            omacus_engine::sync_keys::HISTORY_FULL
        );
        assert!(!session.approval_sent);
        assert!(session.labels.is_empty());
        assert!(session.desk.as_ref().unwrap().export_local().unwrap() == file);
    }

    #[test]
    fn a_pending_device_opens_the_approval_screen() {
        let dir = std::env::temp_dir().join(format!("omacus-approve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::blank(dir.clone(), "http://127.0.0.1:9");
        session.on = true;
        session.screen = Screen::Closed;
        session.pending_id = "harbor".into();
        session.reveal_request();
        assert_eq!(session.screen, Screen::Approve);
        session.screen = Screen::Home;
        session.reveal_request();
        assert_eq!(session.screen, Screen::Home);
        // The invite code is on screen and the other device has typed it.
        session.screen = Screen::Invite;
        session.reveal_request();
        assert_eq!(session.screen, Screen::Approve);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_device_list_says_when_each_one_was_opened() {
        let day = 86_400;
        let now = 1_794_873_600;
        assert_eq!(opened_label(now, now - 60), "Opened today");
        assert_eq!(opened_label(now, now - day - 5), "Opened yesterday");
        assert_eq!(opened_label(now, now - 12 * day), "Opened 12 days ago");
        assert_eq!(opened_label(now, now - 90 * day), "Opened over a month ago");
        // A clock that is behind the other device's does not go negative.
        assert_eq!(opened_label(now, now + 500), "Opened today");

        let dir = std::env::temp_dir().join(format!("omacus-opened-{}", std::process::id()));
        let mut session = Session::blank(dir, "http://127.0.0.1:9");
        // Not linked: nothing is written, and nothing asks for a save.
        session.note_opened(now);
        assert!(!session.dirty);
        assert!(!session.opened_noted);
    }

    #[test]
    fn an_open_invite_keeps_asking_for_the_join() {
        let dir = std::env::temp_dir().join(format!("omacus-invite-open-{}", std::process::id()));
        let mut session = Session::blank(dir, "http://127.0.0.1:9");
        session.on = true;
        assert!(!session.invite_open(), "no code was made");
        session.invite_at = Some(Instant::now());
        assert!(session.invite_open());
        assert!(session.display_shell(&Work::Poll).invite_open());
        // Once a device is waiting, the faster waiting poll takes over.
        session.pending_id = "harbor".into();
        assert!(!session.invite_open());
        session.pending_id.clear();
        // The server has dropped the code by now.
        session.invite_at = Instant::now().checked_sub(Duration::from_secs(INVITE_SECS + 1));
        assert!(!session.invite_open());
    }

    #[test]
    fn background_sync_preserves_navigation_membership() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::blank(dir.path().to_path_buf(), "http://127.0.0.1:9");
        session.on = true;
        session.vault_name = "Personal".into();
        session.set_in_set("trip", true);
        session.set_in_set("scratch", false);
        session.set_in_set("locked", true);
        session.locked.push("locked".into());
        for work in [Work::Poll, Work::SyncNow] {
            let shell = session.display_shell(&work);
            assert_eq!(shell.grouped(), session.grouped());
            assert_eq!(shell.vault_name(), session.vault_name());
            for id in ["trip", "scratch", "locked"] {
                assert_eq!(shell.in_set(id), session.in_set(id), "{id}");
            }
        }
    }

    #[test]
    fn the_invite_code_stays_on_screen_while_a_poll_runs() {
        let dir = std::env::temp_dir().join(format!("omacus-invite-shell-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::blank(dir.clone(), "http://127.0.0.1:9");
        session.on = true;
        session.screen = Screen::Invite;
        session.invite_code = "K7QM-4R2P-9HNX".into();
        session.invite_link = "https://app.omacus.com/#join=harbor".into();
        let shell = session.display_shell(&Work::Poll);
        assert_eq!(shell.screen, Screen::Invite);
        assert_eq!(shell.invite_code(), "K7QM-4R2P-9HNX");
        assert_eq!(shell.invite_modules().ok(), session.invite_modules().ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_list_sheet_names_who_joined_and_who_left() {
        let text = Session::device_change_sentence(&["Harbor".into()], &["Ferry".into()]);
        assert_eq!(
            text,
            "Your device list changed: Harbor was added, Ferry was removed."
        );
        assert_eq!(
            Session::device_change_sentence(&[], &[]),
            "Your device list changed."
        );
    }

    #[test]
    fn a_picked_word_stays_picked() {
        let dir = std::env::temp_dir().join(format!("omacus-pick-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::blank(dir.clone(), "http://127.0.0.1:9");
        session.pick(0, "harbor");
        session.pick(0, "ferry");
        assert_eq!(session.picked(0), Some("ferry"));
        assert_eq!(session.picked(1), None);
        session.set_wrote(true);
        assert!(session.wrote());
        session.set_wrote(false);
        assert!(!session.wrote());
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod checkpoint_tests {
    use super::*;

    #[test]
    fn interrupted_checkpoint_keeps_the_readable_library_and_local_edit() {
        let dir = tempfile::tempdir().unwrap();
        let origin = "http://127.0.0.1:9";
        let password = "synthetic notebook passphrase";
        let mut session = Session::blank(dir.path().into(), origin);
        let mut desk = Desk::start_new().unwrap();
        let words = desk.words().unwrap();
        let picks: Vec<_> = desk::CONFIRM_AT
            .into_iter()
            .map(|n| (n, words[n as usize - 1]))
            .collect();
        desk.confirm_saved(&picks).unwrap();
        session.pages.push(("harbor".into(), "Harbor\n12".into()));
        session.sync_membership_lines();
        let plan = desk
            .seal_library(&session.packed_bytes().unwrap(), &[])
            .unwrap();
        let record = desk.library_record().unwrap();
        let objects: Vec<_> = plan
            .objects
            .into_iter()
            .map(|object| Incoming {
                id: object.id,
                revision: 1,
                body: object.body,
            })
            .collect();
        assert!(!objects.is_empty());
        let device = desk.export_local().unwrap();
        session.desk = Some(desk);
        session.slots = plan.slots;
        let slots = slots_value(&session.slots);
        session.pass_lock = Some(keys::new_pass_lock(password).unwrap());
        session.save_secret().unwrap();
        session.pages[0].1.push_str("\n7");
        session.write_pages().unwrap();

        let file = keys::path(dir.path());
        let original = fs::read(&file).unwrap();
        let tmp = file.with_file_name("device.bin.tmp");
        let reopen = || {
            assert!(fs::read(&file).unwrap() == original);
            let mut loaded = Session::open(dir.path().into(), origin);
            assert!(loaded.pass_locked);
            loaded.pass_buf.push_str(password);
            loaded.submit_pass().unwrap();
            assert_eq!(loaded.pages[0].1, "Harbor\n12\n7");
            assert!(slots_value(&loaded.slots) == slots);
            let desk = loaded.desk.as_mut().unwrap();
            assert!(desk.export_local().unwrap() == device);
            let opened = desk
                .open_library(&record, &objects, &loaded.slots, &[])
                .unwrap();
            let pages = PageSet::from_bytes(&opened.packed).unwrap().pages;
            assert_eq!(pages, [("harbor".into(), "Harbor\n12".into())]);
            loaded
        };

        let next = Desk::start_join().unwrap().public_device();
        session.desk.as_mut().unwrap().approve_new(&next).unwrap();
        fs::create_dir(&tmp).unwrap();
        assert!(session.save_secret().is_err());
        drop(session);
        fs::remove_dir(&tmp).unwrap();

        let mut staged = reopen();
        staged.desk.as_mut().unwrap().approve_new(&next).unwrap();
        staged.dir = dir.path().join("staging");
        staged.save_secret().unwrap();
        fs::copy(keys::path(&staged.dir), &tmp).unwrap();
        drop(staged);

        let mut retry = reopen();
        retry.desk.as_mut().unwrap().approve_new(&next).unwrap();
        let updated = retry.desk.as_ref().unwrap().export_local().unwrap();
        assert!(updated != device);
        retry.save_secret().unwrap();
        drop(retry);
        assert!(!tmp.exists());
        let (plain, _) = keys::open_pass(dir.path(), password).unwrap();
        let (saved, _) = split_blob(&plain).unwrap();
        assert!(saved == updated);
    }
}

#[cfg(test)]
mod tomb_tests {
    use super::*;

    fn remote_with(pages: Vec<(String, String)>, tombstones: Vec<Tombstone>) -> Vec<u8> {
        PageSet {
            doc: Vec::new(),
            pages,
            meta: SyncMeta {
                tombstones,
                ..SyncMeta::default()
            },
        }
        .to_bytes()
        .unwrap()
    }

    #[test]
    fn a_page_from_the_phone_stays_until_a_tombstone_names_it() {
        let dir = std::env::temp_dir().join(format!("omacus-tomb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::blank(dir.clone(), "http://127.0.0.1:9");
        session.pages = vec![
            ("pantry".into(), "Pantry\noats\n".into()),
            ("kept".into(), "Kept\nferry = 40\n".into()),
            ("harbor".into(), "Harbor\ncake\n".into()),
        ];
        session
            .install_remote(
                &remote_with(vec![("kept".into(), "Kept\nferry = 40\n".into())], vec![]),
                false,
            )
            .unwrap();
        assert!(
            session
                .pages
                .iter()
                .any(|(id, text)| id == "pantry" && text.contains("oats"))
        );
        assert!(session.pages.iter().any(|(id, _)| id == "harbor"));
        assert!(
            session.dirty,
            "the pages only here were not published again"
        );
        assert!(session.tombstones.is_empty());

        session.dirty = false;
        session
            .install_remote(
                &remote_with(
                    vec![("kept".into(), "Kept\nferry = 40\n".into())],
                    vec![Tombstone {
                        id: "pantry".into(),
                        rev: 1,
                    }],
                ),
                false,
            )
            .unwrap();
        assert!(!session.pages.iter().any(|(id, _)| id == "pantry"));
        assert!(session.pages.iter().any(|(id, _)| id == "kept"));
        assert!(session.pages.iter().any(|(id, _)| id == "harbor"));
        let parked =
            std::fs::read_to_string(dir.join("trash").join("pantry.txt")).unwrap_or_default();
        assert!(parked.contains("oats"), "{parked}");
        assert!(session.tombstones.iter().any(|tomb| tomb.id == "pantry"));

        session.pages = vec![
            ("pantry".into(), "Pantry\noats\n".into()),
            ("kept".into(), "Kept\nferry = 40\n".into()),
            ("harbor".into(), "Harbor\ncake\n".into()),
        ];
        session.tombstones.clear();
        session
            .install_remote(
                &remote_with(
                    vec![("harbor".into(), "Harbor\ncake\n".into())],
                    vec![
                        Tombstone {
                            id: "pantry".into(),
                            rev: 1,
                        },
                        Tombstone {
                            id: "kept".into(),
                            rev: 2,
                        },
                    ],
                ),
                false,
            )
            .unwrap();
        assert!(
            !session.pages.iter().any(|(id, _)| id == "pantry"),
            "two signed deletes left pantry"
        );
        assert!(
            !session.pages.iter().any(|(id, _)| id == "kept"),
            "two signed deletes left kept"
        );
        assert!(session.pages.iter().any(|(id, _)| id == "harbor"));
        assert_eq!(session.removal_count(), 0, "two deletes asked first");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn typing_while_the_other_device_edits_keeps_both() {
        let dir = std::env::temp_dir().join(format!("omacus-typed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::blank(dir.clone(), "http://127.0.0.1:9");
        let agreed = "Bread\nloaf 2\n";
        session.note_edit("bread", agreed);

        // The other device's line reaches sync while this window is mid-word.
        let theirs = "Bread\nloaf 2\ncrust 1\n";
        session.note_edit("bread", theirs);
        let typed = "Bread\nloaf 2\n\ncrumb";

        let shown = session
            .note_edit_since("bread", agreed, typed)
            .expect("the window was not given the other device's line");
        assert!(shown.contains("crust 1"), "{shown}");
        assert!(shown.contains("crumb"), "{shown}");
        assert_eq!(session.page_text("bread"), Some(shown.as_str()));
        let on_disk = std::fs::read_to_string(dir.join("pages").join("bread.txt")).unwrap();
        assert_eq!(on_disk, shown);

        // Nothing arrived in between: the typed page is the page.
        let next = format!("{shown}s");
        assert_eq!(session.note_edit_since("bread", &shown, &next), None);
        assert_eq!(session.page_text("bread"), Some(next.as_str()));

        // A line removed here stays removed when nothing arrived.
        assert_eq!(session.note_edit_since("bread", &next, "Bread\n"), None);
        assert_eq!(session.page_text("bread"), Some("Bread\n"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn more_than_two_deletes_wait_until_yes() {
        let dir = std::env::temp_dir().join(format!("omacus-mass-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::blank(dir.clone(), "http://127.0.0.1:9");
        session.pages = vec![
            ("pantry".into(), "Pantry\noats\n".into()),
            ("kept".into(), "Kept\nferry = 40\n".into()),
            ("harbor".into(), "Harbor\ncake\n".into()),
        ];
        let packed = remote_with(
            vec![],
            vec![
                Tombstone {
                    id: "pantry".into(),
                    rev: 1,
                },
                Tombstone {
                    id: "kept".into(),
                    rev: 2,
                },
                Tombstone {
                    id: "harbor".into(),
                    rev: 3,
                },
            ],
        );
        session.install_remote(&packed, false).unwrap();
        assert_eq!(
            session.pages.len(),
            3,
            "more than two deletes removed a page"
        );
        assert_eq!(session.removal_count(), 3);
        assert!(removal_sentence(3).contains("3 pages"));
        assert_eq!(
            session.removal_titles(),
            vec!["Pantry".to_string(), "Kept".into(), "Harbor".into()]
        );
        session.decline_removal();
        assert_eq!(session.removal_count(), 0);
        assert!(session.dirty, "keeping the pages was not published");
        session.dirty = false;
        session.install_remote(&packed, false).unwrap();
        assert_eq!(session.pages.len(), 3, "a declined delete removed a page");
        assert_eq!(session.removal_count(), 0, "a declined delete asked again");

        session.removal_declined.clear();
        session.install_remote(&packed, false).unwrap();
        assert_eq!(session.removal_count(), 3);
        session.confirm_removal();
        assert!(session.pages.is_empty(), "yes left a page in the list");
        assert_eq!(session.removal_count(), 0);
        let parked =
            std::fs::read_to_string(dir.join("trash").join("pantry.txt")).unwrap_or_default();
        assert!(parked.contains("oats"), "{parked}");
        assert!(session.tombstones.iter().any(|tomb| tomb.id == "pantry"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn two_libraries_keep_every_page_and_one_welcome() {
        let dir = std::env::temp_dir().join(format!("omacus-fold-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::blank(dir.clone(), "http://127.0.0.1:9");
        let welcome = "# Welcome to Omacus\nA note.\n";
        let mut local_lib = omacus_doc::Library::new();
        local_lib.reconcile("pantry", "Pantry\noats\n", None);
        local_lib.note_written("pantry", "Pantry\noats\n");
        local_lib.reconcile("welcome-b", welcome, None);
        local_lib.note_written("welcome-b", welcome);
        session.doc = local_lib.save();
        session.pages = vec![
            ("pantry".into(), "Pantry\noats\n".into()),
            ("welcome-b".into(), welcome.into()),
        ];
        let mut remote_lib = omacus_doc::Library::new();
        remote_lib.reconcile("harbor", "Harbor\ncake\n", None);
        remote_lib.note_written("harbor", "Harbor\ncake\n");
        remote_lib.reconcile("welcome-a", welcome, None);
        remote_lib.note_written("welcome-a", welcome);
        remote_lib.reconcile("welcome-c", "# Welcome to Omacus\nferry\n", None);
        remote_lib.note_written("welcome-c", "# Welcome to Omacus\nferry\n");
        let remote = PageSet {
            doc: remote_lib.save(),
            pages: vec![
                ("harbor".into(), "Harbor\ncake\n".into()),
                ("welcome-a".into(), welcome.into()),
                ("welcome-c".into(), "# Welcome to Omacus\nferry\n".into()),
            ],
            meta: SyncMeta::default(),
        };
        session
            .install_remote(&remote.to_bytes().unwrap(), false)
            .unwrap();
        assert!(
            session
                .pages
                .iter()
                .any(|(id, text)| id == "pantry" && text.contains("oats")),
            "a page only on this computer was dropped"
        );
        assert!(
            session
                .pages
                .iter()
                .any(|(id, text)| id == "harbor" && text.contains("cake")),
            "a page only on the other library was dropped"
        );
        assert!(
            session.pages.iter().any(|(id, _)| id == "welcome-a"),
            "the earlier welcome page was dropped"
        );
        assert!(
            !session.pages.iter().any(|(id, _)| id == "welcome-b"),
            "an identical welcome page stayed"
        );
        assert!(
            session
                .pages
                .iter()
                .any(|(id, text)| id == "welcome-c" && text.contains("ferry")),
            "a different welcome page was folded away"
        );
        assert!(
            session.tombstones.iter().any(|tomb| tomb.id == "welcome-b"),
            "the identical welcome page was not a signed delete"
        );
        assert!(session.dirty, "the joined pages were not published");
        let shown = omacus_doc::Library::load(&session.doc).unwrap();
        assert!(
            shown
                .snapshot("pantry")
                .unwrap_or_default()
                .contains("oats")
        );
        assert!(
            shown
                .snapshot("harbor")
                .unwrap_or_default()
                .contains("cake")
        );
        assert!(shown.snapshot("welcome-b").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod union_tests {
    use super::*;

    #[test]
    fn a_page_only_on_this_computer_stays_beside_the_other_library() {
        let dir = std::env::temp_dir().join(format!("omacus-union-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::blank(dir.clone(), "http://127.0.0.1:9");
        let pantry = "Pantry\noats\n";
        let kept_local = "Kept\nferry = 40\nbread $2\n";
        let kept_remote = "Kept\nferry = 40\n";
        let harbor = "Harbor\ncake\n";
        session.pages = vec![
            ("pantry".into(), pantry.into()),
            ("kept".into(), kept_local.into()),
            ("harbor".into(), harbor.into()),
        ];
        session.bases = vec![
            ("pantry".into(), hash_text(pantry)),
            ("kept".into(), hash_text(kept_local)),
            ("harbor".into(), hash_text(harbor)),
        ];
        session.membership = vec![
            PageMember {
                id: "pantry".into(),
                rev: 1,
                in_vault: true,
            },
            PageMember {
                id: "kept".into(),
                rev: 1,
                in_vault: true,
            },
            PageMember {
                id: "harbor".into(),
                rev: 1,
                in_vault: false,
            },
        ];
        let mut remote_lib = omacus_doc::Library::new();
        remote_lib.reconcile("kept", kept_remote, None);
        remote_lib.note_written("kept", kept_remote);
        let remote = PageSet {
            doc: remote_lib.save(),
            pages: vec![("kept".into(), kept_remote.into())],
            meta: SyncMeta::default(),
        };
        session
            .install_remote(&remote.to_bytes().unwrap(), false)
            .unwrap();
        let pantry_text = session
            .pages
            .iter()
            .find(|(id, _)| id == "pantry")
            .map(|(_, text)| text.as_str())
            .unwrap_or("");
        assert!(pantry_text.contains("oats"), "{pantry_text}");
        let kept_text = session
            .pages
            .iter()
            .find(|(id, _)| id == "kept")
            .map(|(_, text)| text.as_str())
            .unwrap_or("");
        assert!(kept_text.contains("ferry = 40"), "{kept_text}");
        assert!(!kept_text.contains("bread"), "{kept_text}");
        assert!(
            session
                .pages
                .iter()
                .any(|(id, text)| id == "harbor" && text.contains("cake"))
        );
        assert!(session.dirty, "the page only here was not published again");
        assert!(
            session
                .membership
                .iter()
                .any(|member| member.id == "pantry" && member.in_vault)
        );
        assert!(
            session
                .membership
                .iter()
                .any(|member| member.id == "harbor" && !member.in_vault)
        );
        let shown = omacus_doc::Library::load(&session.doc)
            .unwrap()
            .snapshot("pantry")
            .unwrap_or_default();
        assert!(shown.contains("oats"), "{shown}");
        let packed = PageSet::from_bytes(&session.packed_bytes().unwrap()).unwrap();
        assert!(packed.pages.iter().any(|(id, _)| id == "pantry"));
        assert!(packed.pages.iter().any(|(id, _)| id == "kept"));
        assert!(!packed.pages.iter().any(|(id, _)| id == "harbor"));
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod park_tests {
    use super::*;

    #[test]
    fn a_page_still_here_is_not_parked_when_the_other_side_omits_it() {
        let dir = std::env::temp_dir().join(format!("omacus-park-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("pages")).unwrap();
        fs::write(dir.join("pages").join("pantry.txt"), "Pantry\noats\n").unwrap();
        fs::write(dir.join("pages").join("kept.txt"), "Kept\n1\n").unwrap();
        let mut session = Session::blank(dir.clone(), "http://127.0.0.1:9");
        session.pages = vec![
            ("pantry".into(), "Pantry\noats\n".into()),
            ("kept".into(), "Kept\n1\n".into()),
        ];
        session.bases = vec![
            ("pantry".into(), hash_text("Pantry\noats\n")),
            ("kept".into(), hash_text("Kept\n1\n")),
        ];
        let remote = PageSet {
            doc: Vec::new(),
            pages: vec![("kept".into(), "Kept\n1\n".into())],
            meta: SyncMeta::default(),
        };
        session
            .install_remote(&remote.to_bytes().unwrap(), false)
            .unwrap();
        assert_eq!(session.page_text("pantry"), Some("Pantry\noats\n"));
        assert_eq!(session.page_text("kept"), Some("Kept\n1\n"));
        assert!(!dir.join("trash").join("pantry.txt").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_local_page_keeps_its_destination_when_first_saved() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::blank(dir.path().to_path_buf(), "http://127.0.0.1:9");
        session.on = true;
        session.set_in_set("scratch", false);
        session.note_edit("scratch", "Scratch\n80 * 3\n");
        assert!(!session.in_set("scratch"));
    }

    #[test]
    fn local_trash_keeps_its_vault_when_restored() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::blank(dir.path().to_path_buf(), "http://127.0.0.1:9");
        session.on = true;
        session.note_edit("scratch", "Scratch\n80 * 3\n");
        session.set_in_set("scratch", false);
        session.delete_page("scratch");
        assert!(!session.in_set("scratch"));
        session.restore_page("scratch", "Scratch\n80 * 3\n");
        assert!(!session.in_set("scratch"));
        assert_eq!(session.page_text("scratch"), Some("Scratch\n80 * 3\n"));
    }

    #[test]
    fn a_delete_during_a_pull_parks_the_latest_on_disk_edit() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::blank(dir.path().to_path_buf(), "http://127.0.0.1:9");
        session.note_edit("map", "Map\nroute 3");
        fs::write(dir.path().join("pages/map.txt"), "Map\nroute 4").unwrap();
        session
            .park_removed(&[("map".into(), "Map\nroute 3".into())])
            .unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("trash/map.txt")).unwrap(),
            "Map\nroute 4"
        );
    }

    #[test]
    fn a_failed_move_to_trash_leaves_the_page_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::blank(dir.path().to_path_buf(), "http://127.0.0.1:9");
        session.note_edit("map", "Map\nroute 3");
        fs::write(dir.path().join("trash"), "unavailable").unwrap();
        session.delete_page("map");
        assert!(!session.error.is_empty());
        assert_eq!(session.page_text("map"), Some("Map\nroute 3"));
        assert_eq!(
            fs::read_to_string(dir.path().join("pages/map.txt")).unwrap(),
            "Map\nroute 3"
        );
        assert!(session.tombstones.is_empty());
    }

    #[test]
    fn restore_puts_a_recently_deleted_page_back() {
        let dir = std::env::temp_dir().join(format!("omacus-restore-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut session = Session::blank(dir.clone(), "http://127.0.0.1:9");
        session
            .park_removed(&[("pantry".into(), "Pantry\noats\n".into())])
            .unwrap();
        let trashed = fs::read_to_string(dir.join("trash").join("pantry.txt")).unwrap();
        assert!(trashed.contains("oats"));
        session.restore_page("pantry", "Pantry\noats\n");
        assert_eq!(session.page_text("pantry"), Some("Pantry\noats\n"));
        let _ = fs::remove_dir_all(&dir);
    }
}
