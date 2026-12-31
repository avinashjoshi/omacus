//! The calculator window: a sidebar of sheets, the sheet text, and live results on the right.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Key,
    Margin, Modifiers, Order, Pos2, Rect, Sense, TextEdit, Vec2, ViewportCommand, pos2, vec2,
};

use crate::calc::Calculator;
use crate::design;
use crate::help;
use crate::highlight;
use crate::pdf;
use crate::preview;
use crate::rates::Rates;
use crate::settings::{self, Settings};
use crate::sheets::{Place, SIDEBAR_MAX, SIDEBAR_MIN, SideKind, Store, Trashed, heading_of};
use crate::sync;
use crate::theme::{self, Theme};
use crate::update::{self, Method, State, Updates};
use omacus_engine::{self as engine, Engine, Kind, LineResult, complete};
use zeroize::Zeroize;

const FONT_SIZE: f32 = 16.0;
const GAP: f32 = theme::token::SPACE_6;
const READING_WIDTH: f32 = 832.0;
/// Collapsed sidebar: an expand button, + and the logo, not an overlay tab. Its
/// logo sits where the open sidebar's is, 24 points in.
const SIDEBAR_RAIL: f32 = 48.0;
const MIN_NOTE: f32 = 420.0;
/// The sidebar's top row is as tall as ⋯ above the sheet, and level with it.
const BAR_ROW: f32 = 28.0;
/// Sidebar buttons are this square, centered over the rows' ⋯.
const ICON_BOX: f32 = 24.0;
/// Every sheet row is this tall, so a long name cannot wrap into the next one.
const SIDEBAR_ROW: f32 = 28.0;
const SCROLLBAR_ROOM: f32 = 12.0;
const SAVE_DELAY: Duration = Duration::from_millis(400);
const COPIED_FOR: Duration = Duration::from_millis(900);
/// A name hint waits this long after the last keystroke on its line.
const HINT_IDLE: Duration = Duration::from_millis(600);
const TRASH_REFRESH: Duration = Duration::from_millis(500);

const WELCOME: &str = "\
# Welcome to Omacus
// Type on the left, results appear on the right.
// Click a result to copy it. Press F1 for help and shortcuts.
// Pages are listed in the sidebar. Ctrl+B collapses it, Ctrl+J jumps to one.
// The Examples folder has a few short pages. Monthly budget reads @trip.total.

Rent: $1,450
Groceries $320 + $85
Internet €40 in USD
total

rate = $85/hour
rate * 6 hours * 4
prev in INR

20% of 340
15% off $1,299
$120 as % of $480

3.5 km in miles
2 hours + 45 min in minutes
72 fahrenheit in celsius
10 GB / 4

3pm PST in IST
time in Tokyo
today + 3 weeks
";

/// The autocomplete popup.
struct Popup {
    /// Char range of the word being completed.
    start: usize,
    end: usize,
    items: Vec<complete::Suggestion>,
    selected: usize,
    anchor: Pos2,
    /// The anchor was measured from the editor. A shortcut opens the popup
    /// before that measurement exists.
    anchored: bool,
    /// Opened with Ctrl+Space. Enter accepts only then; otherwise Enter is a newline.
    explicit: bool,
}

/// The value under the pointer, kept so a hover does not recompute every frame.
#[derive(Default)]
struct HoverCache {
    cursor: Option<usize>,
    hit: Option<engine::Hover>,
    pending: Option<mpsc::Receiver<Option<engine::Hover>>>,
}

impl HoverCache {
    fn invalidate(&mut self) {
        self.cursor = None;
        self.hit = None;
    }

    fn needs_lookup(&mut self, cursor: usize) -> bool {
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return false,
                Ok(hit) if self.cursor.is_some() => self.hit = hit,
                _ => {}
            }
            self.pending = None;
        }
        self.cursor != Some(cursor)
            && !self
                .hit
                .as_ref()
                .is_some_and(|hit| (hit.start..=hit.end).contains(&cursor))
    }
}

/// F2 or Rename variable: an inline field for the new name.
#[derive(Clone)]
struct RenameSession {
    /// Char index that `binding_at` was opened on.
    cursor: usize,
    token_start: usize,
    buffer: String,
    error: Option<String>,
    focus: bool,
}

/// The definition's name was edited in the page. Offer to update the uses.
#[derive(Clone)]
struct RefPrompt {
    spans: Vec<(usize, usize)>,
    old_name: String,
    new_name: String,
    label: String,
    /// False when the message is a collision, which has no button.
    apply: bool,
    collision: bool,
}

/// One undo restores every page a rename rewrote.
#[derive(Clone)]
struct CrossUndo {
    id: String,
    before_text: String,
    before_handle: String,
    after_text: String,
    /// id, text, handle before the rename.
    others: Vec<(String, String, String)>,
    armed: bool,
}

/// The Handle… field for the page's short name.
struct HandleEdit {
    id: String,
    buffer: String,
    error: Option<String>,
    focus: bool,
}

fn ref_prompt_from(edit: engine::rename::DefinitionEdit) -> RefPrompt {
    let label = edit.message();
    let apply = !edit.collision && edit.references > 0;
    RefPrompt {
        spans: edit
            .spans
            .iter()
            .map(|span| (span.start, span.end))
            .collect(),
        old_name: edit.old_name,
        new_name: edit.new_name,
        label,
        apply,
        collision: edit.collision,
    }
}

enum SheetAction {
    Find(usize),
    Select(usize),
    New,
    Delete(usize),
    Move(usize, isize),
    /// Copy a sheet as text with its answers lined up.
    Copy(usize),
    /// Copy a sheet as a Markdown table.
    CopyMarkdown(usize),
    /// Copy a link that opens the sheet in a browser (or in Omacus).
    Share(usize),
    /// Rename the variable under the caret. F2.
    Rename,
    /// Rendered markdown, with each answer in brackets. Ctrl+P.
    Preview,
    /// Edit the page's `@handle` name.
    Handle(usize),
    /// A folder at the root, or inside `Some` folder when that isn't already nested.
    NewFolderAt(Option<String>),
    /// A page at the top of a folder. `None` is the root.
    NewIn(Option<String>),
    MoveTo(usize),
    /// Ask before a page joins My pages, or leaves them on this computer.
    SyncSet(usize, bool),
    ToggleFolder(String),
    RenameFolder(String),
    DeleteFolder(String),
    LockPage(usize),
    LockFolder(String),
    UnlockFolder(String),
    ChangePage(usize),
    ChangeFolder(String),
    RemovePage(usize),
    RemoveFolder(String),
    LockNow,
}

/// Password dialog. Unlocking the page on screen uses the page itself, not this.
#[derive(Clone)]
enum LockAsk {
    CreatePage(String),
    CreateFolder(String),
    UnlockFolder(String),
    ChangePage(String),
    ChangeFolder(String),
    RemovePage(String),
    RemoveFolder(String),
}

/// What the page menu needs to know about a lock. `lock` is `Some(true)` when closed.
#[derive(Clone, Copy)]
struct PageMenu {
    covered: bool,
    lock: Option<bool>,
}

/// What a sidebar drag is carrying.
#[derive(Clone, Debug)]
struct DragPayload {
    id: String,
    folder: bool,
}

/// Where a drag may land, filled in while the sidebar rows are drawn.
struct DropTarget<'a> {
    folder: bool,
    collapsed: bool,
    dropped: &'a mut Option<(String, Place)>,
    expand_id: &'a mut Option<String>,
}

/// A folder whose name is being typed in a real text field.
#[derive(Clone)]
struct FolderRename {
    id: String,
    text: String,
    /// Select the whole name on the next frame, so typing replaces it.
    select_all: bool,
}

enum PendingDelete {
    Page(String),
    Folder(String),
}

/// A message at the bottom of the window.
struct Toast {
    text: String,
    at: Instant,
    /// Offers Undo for a deleted sheet, or for a page moved between sets.
    undo: bool,
    /// Undo puts a page back in the set it just left.
    sync_move: bool,
    error: bool,
    /// Stays until replaced ("Working out the answers to copy…").
    working: bool,
    /// "Open folder" after an export.
    open_folder: Option<std::path::PathBuf>,
}

/// An export waiting for Replace / Cancel.
struct PendingExport {
    path: std::path::PathBuf,
    folder_label: String,
    file_name: String,
    title: String,
    blocks: Vec<omacus_engine::markdown::Block>,
    column: bool,
}

impl Toast {
    fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            at: Instant::now(),
            undo: false,
            sync_move: false,
            error: false,
            working: false,
            open_folder: None,
        }
    }
    fn saved(text: impl Into<String>, dir: std::path::PathBuf) -> Self {
        Self {
            open_folder: Some(dir),
            ..Self::info(text)
        }
    }
    fn working(text: &str) -> Self {
        Self {
            working: true,
            ..Self::info(text)
        }
    }
    fn undo(text: String) -> Self {
        Self {
            undo: true,
            ..Self::info(text)
        }
    }
    fn moved(text: String) -> Self {
        Self {
            undo: true,
            sync_move: true,
            ..Self::info(text)
        }
    }
    fn error(text: String) -> Self {
        Self {
            error: true,
            ..Self::info(text)
        }
    }
    fn lasts(&self) -> Duration {
        Duration::from_millis(if self.working {
            120_000
        } else if self.undo || self.open_folder.is_some() {
            6000
        } else if self.error {
            5000
        } else {
            1600
        })
    }
}

/// Ctrl+J (Cmd+J on Mac): find a sheet by name (or by something written in it).
#[derive(Default)]
struct Switcher {
    query: String,
    selected: usize,
}

/// Where Enter goes in the switcher: an open page, one in the trash, or Settings.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Jump {
    Sheet(usize),
    Trash(String),
    Settings,
    NewFolder,
    MoveToFolder,
    /// F2: rename the variable under the caret.
    Rename,
}

struct Hit {
    title: String,
    jump: Jump,
    badge: &'static str,
}

/// A shortcut handled before the editor, so a held key can't type or flicker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shortcut {
    ToggleSwitcher,
    FindPage,
    PrevSheet,
    NextSheet,
    Quit,
    Dismiss,
    Settings,
    ToggleAnswers,
    Preview,
}

/// Sheets matching the switcher's query, best first: title starts with it, title
/// contains it, title has its letters in order, then sheets that mention it.
fn find_sheets(titles: &[String], texts: &[&str], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (0..titles.len()).collect();
    }
    let in_order = |hay: &str| {
        let mut chars = hay.chars();
        q.chars()
            .filter(|c| !c.is_whitespace())
            .all(|c| chars.any(|h| h == c))
    };
    let mut ranked: Vec<(u8, usize)> = titles
        .iter()
        .zip(texts)
        .enumerate()
        .filter_map(|(i, (title, text))| {
            let title = title.to_lowercase();
            let rank = if title.starts_with(&q) {
                0
            } else if title.contains(&q) {
                1
            } else if in_order(&title) {
                2
            } else if text.to_lowercase().contains(&q) {
                3
            } else {
                return None;
            };
            Some((rank, i))
        })
        .collect();
    ranked.sort();
    ranked.into_iter().map(|(_, i)| i).collect()
}

/// A copy waiting on its answers: the text as it was when asked, how to lay it out,
/// what to say when it's done, and whether the window has kept focus since (a copy
/// that lands after you've switched away could replace what you copied there).
struct PendingCopy {
    sheet: String,
    text: String,
    format: fn(&str, &[LineResult]) -> String,
    done: &'static str,
    focused: bool,
}

fn answer_to_copy(
    results: &[LineResult],
    complete: bool,
    line: Option<usize>,
) -> Option<(usize, &str)> {
    let line = match line {
        Some(line) => line,
        None if complete => results.iter().rposition(|r| !r.display.is_empty())?,
        None => return None,
    };
    let result = results.get(line)?;
    (!result.stale && !result.display.is_empty()).then_some((line, &result.display))
}

pub struct OmacusApp {
    store: Store,
    results: Vec<LineResult>,
    /// The text `results` are lined up with, and whether they were worked out for
    /// exactly that text (otherwise they're older answers moved to their lines while
    /// the new ones are on their way).
    results_text: String,
    results_exact: bool,
    vars: HashSet<String>,
    highlighted: Option<Arc<egui::text::LayoutJob>>,
    /// For the help's examples.
    engine: Engine,
    /// The sheet on screen is calculated by `calc`. Copies whose answers aren't on
    /// screen yet are worked out by `copier`, one at a time: a newer copy replaces
    /// the one waiting.
    calc: Calculator,
    copier: Calculator,
    copy: Option<PendingCopy>,
    rates: Rates,
    rates_seen: u64,
    theme: Theme,
    theme_changed: Arc<AtomicBool>,
    system_dark: bool,
    settings: Settings,
    /// Export that already has a file at the destination, waiting for Replace.
    pending_export: Option<PendingExport>,
    /// Ctrl+P: the page rendered as markdown. Esc returns to editing.
    page_preview: bool,
    dirty_since: Option<Instant>,
    copied: Option<(usize, Instant)>,
    /// A short confirmation at the bottom of the window ("Sheet copied…").
    toast: Option<Toast>,
    /// When a save last failed, so the error isn't repeated every 400ms.
    save_error_at: Option<Instant>,
    /// When another window's changes were last looked for, and whether this one had focus.
    synced_at: Instant,
    focused: bool,
    #[cfg(target_os = "linux")]
    launch_chord: LaunchChord,
    switcher: Option<Switcher>,
    side_scope: SidePass,
    page_find: crate::page_find::PageFind,
    side_query: String,
    side_scroll: SideScroll,
    side_drawer: bool,
    side_trash_open: bool,
    /// A page or folder waiting for a delete confirmation. Escape cancels.
    pending_delete: Option<PendingDelete>,
    /// Page id whose Move-to-folder list is open.
    move_page: Option<String>,
    /// Folder rename field. The sheet keeps focus; keystrokes land here.
    rename_folder: Option<FolderRename>,
    /// Collapsed folder id a drag has been hovering, and since when.
    drag_expand: Option<(String, Instant)>,
    /// Trash id shown read-only. Clicking a deleted sheet opens this; it does not restore.
    preview: Option<String>,
    /// Pages waiting for a permanent deletion confirmation.
    trash_purge: Option<TrashPurge>,
    /// `trash/` listing, refreshed at most every `TRASH_REFRESH`.
    trash: Vec<Trashed>,
    trash_at: Option<Instant>,
    /// When the sheet text last changed, for holding name hints while typing.
    edited_at: Instant,
    /// Line the caret is on, if the editor reported a cursor.
    cursor_line: Option<usize>,
    ctx: egui::Context,
    evaluated_at: Instant,
    popup: Option<Popup>,
    hover: HoverCache,
    /// Inline rename, opened with F2 or Rename variable.
    rename: Option<RenameSession>,
    /// Enter was pressed in the rename field this frame.
    rename_commit: bool,
    /// Enter was pressed in the folder-name field this frame.
    rename_folder_commit: bool,
    /// Open a rename on this char index once the editor has been shown.
    rename_at: Option<usize>,
    /// Char index the context menu was opened on.
    rename_menu_at: Option<usize>,
    /// "Update N references?" after a definition's name was edited.
    ref_prompt: Option<RefPrompt>,
    /// Pages rewritten together, restored by one undo.
    cross_undo: Option<CrossUndo>,
    /// Handle… dialog.
    handle_edit: Option<HandleEdit>,
    /// Enter was pressed in the handle field this frame.
    handle_commit: bool,
    /// Open this page after the editor has finished drawing.
    pending_open: Option<String>,
    /// The page before the definition rename started, so typing the new name
    /// one letter at a time still finds the original references.
    ref_base: Option<String>,
    /// Esc or Dismiss hides the prompt until the edit is no longer that rename.
    ref_dismissed: bool,
    /// The page editor, so a rename can be one undo step.
    editor_id: Option<egui::Id>,
    /// Screenshot hook: open the rename field on the sample page.
    demo_rename: bool,
    /// Cursor to apply to the editor after it is next shown.
    pending_cursor: Option<usize>,
    /// Sheets whose saved cursor has been put back this session.
    restored: HashSet<String>,
    reveal_while_calculating: Option<egui::Id>,
    visible_caret: Option<(egui::Id, Vec2)>,
    pending_navigation: Vec<egui::Event>,
    focus_editor: bool,
    title: String,
    help: Option<help::Tab>,
    shortcut_search: Option<String>,
    updates: Updates,
    update_open: bool,
    /// The Sync tab was opened on purpose. A later dismiss does not reopen it.
    sync_tab_armed: bool,
    reset_asked: bool,
    backup_to_restore: Option<crate::backup::Backup>,
    quit_without_saving: bool,
    /// Sync in this window. Pages stay files. A sealed copy is what leaves.
    sync: sync::Session,
    /// The session is on a background step. The window keeps drawing a shell.
    sync_job: Option<std::sync::mpsc::Receiver<sync::Session>>,
    sync_poll: Instant,
    /// Each open page as the window and sync last both had it. A page that
    /// differs from this was typed in here, or changed by the other device.
    sync_base: HashMap<String, String>,
    /// Last sidebar and settings written into the library.
    shared_noted: String,
    /// A pull changed the theme. The next frame paints it.
    theme_from_sync: bool,
    /// Page id and the set it should return to if Undo is tapped.
    sync_undo: Option<(String, bool)>,
    /// The app icon, small (sidebar, help rail) and large (About).
    logo: help::Logo,
    /// Developer option for the website: `OMACUS_SCREENSHOT=out.png` saves the window's
    /// own pixels (nothing behind it) and quits.
    screenshot: Option<(std::path::PathBuf, u32)>,
    lock_ask: Option<LockAsk>,
    lock_password: String,
    lock_confirm: String,
    lock_current: String,
    lock_error: String,
    /// The password field takes focus on the frame the dialog opens.
    lock_focus: bool,
    /// Folder to add a page to once its password is entered.
    pending_new: Option<String>,
    /// Password typed into the locked-page prompt.
    gate_password: String,
    gate_error: String,
    /// Last key or pointer, for the idle lock.
    last_input: Instant,
    /// Local proof. The window saves its own pixels once each state is on screen.
    e2e_shots: Option<std::path::PathBuf>,
    e2e_auto: String,
    e2e_hold: u32,
    e2e_shot_pending: bool,
    e2e_shot_name: Option<String>,
    e2e_auto_done: bool,
    e2e_invited: bool,
    e2e_edit_done: bool,
    e2e_seen: bool,
    e2e_status_sig: String,
}

impl OmacusApp {
    fn new(cc: &eframe::CreationContext<'_>, fonts: FontDefinitions) -> Self {
        cc.egui_ctx.set_fonts(fonts);

        let ctx = cc.egui_ctx.clone();
        let rates = Rates::load(move || ctx.request_repaint());
        let ctx = cc.egui_ctx.clone();
        let theme_changed = theme::watch(move || ctx.request_repaint());

        let system_dark = is_system_dark(&cc.egui_ctx);
        let settings = settings::load();
        settings::remember(&settings);
        let theme = if std::env::var("OMACUS_SYNC_CARD").is_ok()
            || std::env::var("OMACUS_SCREENSHOT_THEME").ok().as_deref() == Some("dusk")
        {
            let light = std::env::var("OMACUS_SCREENSHOT_THEME").ok().as_deref() == Some("light");
            Theme::resolve(
                if light {
                    settings::ThemeChoice::Light
                } else {
                    settings::ThemeChoice::Dusk
                },
                !light,
            )
        } else if std::env::var("OMACUS_SYNC_SCREEN").is_ok() {
            let light = std::env::var("OMACUS_SCREENSHOT_THEME").ok().as_deref() == Some("light");
            Theme::resolve(
                if light {
                    settings::ThemeChoice::Light
                } else {
                    settings::ThemeChoice::Dark
                },
                !light,
            )
        } else {
            Theme::resolve(settings.theme, system_dark)
        };
        apply_visuals(&cc.egui_ctx, &theme);

        let ctx = cc.egui_ctx.clone();
        let updates = Updates::check(move || ctx.request_repaint());

        let mut app = Self {
            store: Store::load(WELCOME),
            results: Vec::new(),
            results_text: String::new(),
            results_exact: false,
            vars: HashSet::new(),
            highlighted: None,
            engine: Engine::new(rates.table()).with_clock(engine::monotonic_ms),
            calc: {
                let repaint = cc.egui_ctx.clone();
                Calculator::new(
                    Engine::new(rates.table()).with_clock(engine::monotonic_ms),
                    move || repaint.request_repaint(),
                )
            },
            copier: {
                let repaint = cc.egui_ctx.clone();
                Calculator::new(
                    Engine::new(rates.table()).with_clock(engine::monotonic_ms),
                    move || repaint.request_repaint(),
                )
            },
            copy: None,
            rates_seen: rates.version(),
            rates,
            theme,
            theme_changed,
            system_dark,
            settings,
            pending_export: std::env::var("OMACUS_SCREENSHOT_HELP")
                .is_ok_and(|t| t == "replace")
                .then(|| PendingExport {
                    path: pdf::default_export_dir().join("Trip Budget.pdf"),
                    folder_label: "Downloads".into(),
                    file_name: "Trip Budget.pdf".into(),
                    title: "Trip Budget".into(),
                    blocks: Vec::new(),
                    column: true,
                }),
            page_preview: std::env::var("OMACUS_SCREENSHOT_HELP").is_ok_and(|t| t == "preview"),
            dirty_since: None,
            copied: None,
            toast: None,
            save_error_at: None,
            synced_at: Instant::now(),
            focused: true,
            #[cfg(target_os = "linux")]
            launch_chord: LaunchChord::Inactive,
            ctx: cc.egui_ctx.clone(),
            evaluated_at: Instant::now(),
            popup: None,
            hover: HoverCache::default(),
            rename: None,
            rename_commit: false,
            rename_folder_commit: false,
            rename_at: None,
            rename_menu_at: None,
            ref_prompt: None,
            cross_undo: None,
            handle_edit: None,
            handle_commit: false,
            pending_open: None,
            ref_base: None,
            ref_dismissed: false,
            editor_id: None,
            demo_rename: false,
            pending_cursor: None,
            restored: HashSet::new(),
            reveal_while_calculating: None,
            visible_caret: None,
            pending_navigation: Vec::new(),
            focus_editor: true,
            title: String::new(),
            updates,
            logo: help::Logo {
                small: load_logo(
                    &cc.egui_ctx,
                    "small",
                    include_bytes!("../assets/icon-64.png"),
                ),
                large: load_logo(
                    &cc.egui_ctx,
                    "large",
                    include_bytes!("../assets/icon-256.png"),
                ),
            },
            // With OMACUS_SCREENSHOT, "update" opens the update window instead of help.
            update_open: std::env::var("OMACUS_SCREENSHOT_HELP").is_ok_and(|t| t == "update"),
            sync_tab_armed: false,
            reset_asked: false,
            backup_to_restore: None,
            quit_without_saving: false,
            sync: {
                let session = sync::Session::open(sync_dir(), &sync_origin());
                let ctx = cc.egui_ctx.clone();
                session.wake_with(move || ctx.request_repaint());
                session
            },
            sync_job: None,
            sync_poll: Instant::now(),
            sync_base: HashMap::new(),
            shared_noted: String::new(),
            theme_from_sync: false,
            sync_undo: None,
            switcher: std::env::var("OMACUS_SCREENSHOT_HELP")
                .is_ok_and(|t| t == "switcher")
                .then(|| Switcher {
                    query: "k".into(),
                    selected: 0,
                }),
            side_scope: SidePass::All,
            page_find: crate::page_find::PageFind::default(),
            side_query: String::new(),
            side_scroll: SideScroll::default(),
            side_drawer: false,
            side_trash_open: false,
            pending_delete: None,
            move_page: None,
            rename_folder: None,
            drag_expand: None,
            preview: None,
            trash_purge: None,
            trash: Vec::new(),
            trash_at: None,
            edited_at: Instant::now()
                .checked_sub(HINT_IDLE)
                .unwrap_or_else(Instant::now),
            cursor_line: None,
            shortcut_search: None,
            help: match std::env::var("OMACUS_SCREENSHOT_HELP").ok().as_deref() {
                Some(
                    "update" | "switcher" | "preview" | "replace" | "rename" | "renamed" | "picker"
                    | "hover" | "pick",
                )
                | None => None,
                Some("settings") => Some(help::Tab::Settings),
                Some(name) => Some(help::Tab::from_name(name)),
            },
            screenshot: std::env::var_os("OMACUS_SCREENSHOT").map(|p| (p.into(), 0)),
            lock_ask: None,
            lock_password: String::new(),
            lock_confirm: String::new(),
            lock_current: String::new(),
            lock_error: String::new(),
            lock_focus: false,
            pending_new: None,
            gate_password: String::new(),
            gate_error: String::new(),
            last_input: Instant::now(),
            e2e_shots: std::env::var_os("OMACUS_E2E_SHOT_DIR").map(std::path::PathBuf::from),
            e2e_auto: std::env::var("OMACUS_E2E_AUTO").unwrap_or_default(),
            e2e_hold: 0,
            e2e_shot_pending: false,
            e2e_shot_name: None,
            e2e_auto_done: false,
            e2e_invited: false,
            e2e_edit_done: false,
            e2e_seen: false,
            e2e_status_sig: String::new(),
        };
        if let Ok(kind) = std::env::var("OMACUS_SYNC_SCREEN") {
            seed_sync_screen(&mut app.store, &kind);
            app.sync.adopt(local_pages(&app.store));
            app.sync.preview(&kind);
            if kind == "waiting"
                && let Some(sheet) = app.store.sheets.iter().find(|s| s.heading() == "Scratch")
            {
                let id = sheet.id.clone();
                app.sync.set_in_set(&id, false);
            }
            if kind == "list-sheet" || kind == "list" {
                app.sync.show_home();
            }
            if app.sync.screen != sync::Screen::Closed {
                app.help = Some(help::Tab::Sync);
                app.sync_tab_armed = true;
            }
        }
        if let Ok(kind) = std::env::var("OMACUS_SYNC_CARD") {
            app.sync.adopt(local_pages(&app.store));
            app.sync.preview(&kind);
            if kind == "list-sheet" || kind == "list" || kind == "list-changed" {
                app.sync.show_home();
            }
            if app.sync.screen != sync::Screen::Closed || app.sync.move_pending().is_some() {
                app.help = Some(help::Tab::Sync);
                app.sync_tab_armed = true;
            }
        }
        if let Ok(mode) = std::env::var("OMACUS_SCREENSHOT_HELP")
            && (mode == "rename" || mode == "renamed")
        {
            let sample = "\
# Northwind

rent = 1,200
rent * 2
rental = rent + 50
# the rent is due
100 TRY
";
            let at = sample
                .match_indices("rent")
                .nth(1)
                .map(|(i, _)| i)
                .unwrap_or(0);
            app.store.current().text = if mode == "renamed" {
                engine::rename::rename_variable(sample, at, "fee")
                    .map(|renamed| renamed.text)
                    .unwrap_or_else(|_| sample.to_string())
            } else {
                sample.to_string()
            };
            app.store.current().mark_dirty();
            app.demo_rename = mode == "rename";
        }
        if std::env::var("OMACUS_SCREENSHOT_HELP").ok().as_deref() == Some("pick") {
            app.store.demo_line_conflict();
        }
        app.e2e_prepare();
        app.evaluate();
        app
    }

    /// Unlock a proof window and, when asked, start a join. The passphrase is read
    /// from a file and not kept.
    fn e2e_prepare(&mut self) {
        if std::env::var("OMACUS_E2E_UNLOCK").ok().as_deref() != Some("1") {
            return;
        }
        let Ok(path) = std::env::var("OMACUS_E2E_PASS_FILE") else {
            return;
        };
        let Ok(mut pass) = std::fs::read_to_string(path) else {
            return;
        };
        let mut pass_text = pass.trim().to_string();
        pass.clear();
        if self.sync.screen == sync::Screen::PassEnter {
            self.sync.pass_buf().clone_from(&pass_text);
            if self.sync.submit_pass().is_err() {
                eprintln!("omacus: e2e unlock failed");
            }
            pass_text.zeroize();
        } else if std::env::var("OMACUS_E2E_JOIN_FILE").is_ok() {
            self.sync.choose_passphrase();
            self.sync.pass_buf().clone_from(&pass_text);
            self.sync.pass_again().clone_from(&pass_text);
            if self.sync.submit_pass().is_err() {
                eprintln!("omacus: e2e unlock failed");
                pass_text.zeroize();
                return;
            }
            self.sync.set_name("Harbor desk");
            if let Ok(code_path) = std::env::var("OMACUS_E2E_JOIN_FILE")
                && let Ok(mut code) = std::fs::read_to_string(code_path)
            {
                let mut trimmed = code.trim().to_string();
                code.zeroize();
                if self.sync.submit_join(&trimmed).is_err() {
                    eprintln!("omacus: e2e join failed");
                }
                trimmed.zeroize();
            }
            pass_text.zeroize();
        } else {
            pass_text.zeroize();
        }
        self.sync_poll = Instant::now() - Duration::from_secs(60);
    }

    /// Every page a `@handle.name` can read, including Recently deleted.
    /// `for_rename` marks a page another window has written since we read it.
    fn page_catalog(&self, for_rename: bool) -> Vec<engine::xref::Page> {
        let active = self.store.sheets[self.store.active].id.clone();
        let mut seen = HashSet::new();
        let mut pages = Vec::new();
        for sheet in &self.store.sheets {
            seen.insert(sheet.id.clone());
            let elsewhere = for_rename && sheet.id != active && self.store.opened_elsewhere(sheet);
            pages.push(self.store.as_reference(sheet, false, elsewhere));
        }
        for sheet in self.store.pending_sheets() {
            if !seen.insert(sheet.id.clone()) {
                continue;
            }
            pages.push(self.store.as_reference(sheet, true, false));
        }
        for item in &self.trash {
            if !seen.insert(item.id.clone()) {
                continue;
            }
            pages.push(engine::xref::Page {
                id: item.id.clone(),
                handle: item.handle.clone(),
                title: item.title.clone(),
                text: item.text.clone(),
                locked: item.locked,
                deleted: true,
                elsewhere: false,
            });
        }
        pages
    }

    /// Ask for fresh answers; they arrive in `take_answers`.
    fn evaluate(&mut self) {
        for result in &mut self.results {
            result.stale = true;
        }
        self.evaluate_edit();
    }

    fn evaluate_edit(&mut self) {
        self.results_exact = false;
        self.hover.invalidate();
        self.refresh_trash(false);
        let pages = if self.store.current().text.contains('@') {
            self.page_catalog(false)
        } else {
            Vec::new()
        };
        let sheet = self.store.current();
        self.calc
            .request_with(&sheet.id, &sheet.handle, &sheet.text, &pages);
        if self
            .copy
            .as_ref()
            .is_some_and(|copy| copy.sheet == sheet.id && copy.text == sheet.text)
        {
            self.copier
                .request_with(&sheet.id, &sheet.handle, &sheet.text, &pages);
        }
        if self.results_text != sheet.text {
            self.results = engine::realign(&self.results_text, &self.results, &sheet.text);
            self.results_text = sheet.text.clone();
        }
        let vars = engine::defined_variables(&sheet.text);
        if self.vars != vars {
            self.highlighted = None;
            self.vars = vars;
        }
        self.evaluated_at = Instant::now();
    }

    /// Copy sheet `i` with its answers, as `format` lays them out. The answers on
    /// screen are used when they're up to date; otherwise they're worked out by
    /// `copier`, so the window never waits on a slow line, and copied when they arrive.
    fn copy_with(
        &mut self,
        i: usize,
        format: fn(&str, &[LineResult]) -> String,
        done: &'static str,
    ) {
        let id = self.store.sheets[i].id.clone();
        let handle = self.store.sheets[i].handle.clone();
        let text = self.store.sheets[i].text.clone();
        if i == self.store.active && self.results_exact && self.results_text == text {
            self.copy = None;
            self.ctx.copy_text(format(&text, &self.results));
            self.toast = Some(Toast::info(done));
            return;
        }
        let pages = self.page_catalog(false);
        self.copier.request_with(&id, &handle, &text, &pages);
        self.copy = Some(PendingCopy {
            sheet: id,
            text,
            format,
            done,
            focused: true,
        });
        self.toast = Some(Toast::working("Working out the answers to copy\u{2026}"));
    }

    /// The waiting copy, once its answers are in.
    fn take_copy(&mut self, ctx: &egui::Context) {
        let Some(done) = self.copier.take().filter(|d| d.complete) else {
            return;
        };
        let Some(copy) = self
            .copy
            .take_if(|c| c.sheet == done.sheet && c.text == done.text)
        else {
            return;
        };
        if copy.focused {
            ctx.copy_text((copy.format)(&copy.text, &done.results));
            self.toast = Some(Toast::info(copy.done));
        } else {
            self.toast = Some(Toast::info(
                "Answers ready, not copied: you switched away while they were worked out",
            ));
        }
    }

    /// Answers from the calculator, for the sheet on screen. While the newest are
    /// on their way, the last ones stay, lined up with their lines (a line typed a
    /// moment ago has none yet).
    fn take_answers(&mut self) {
        if let Some(done) = self.calc.take()
            && done.sheet == self.store.current().id
        {
            let text = &self.store.current().text;
            self.results_exact = done.complete && done.text == *text;
            self.results = if self.results_exact {
                done.results
            } else {
                // Some still on their way: those lines keep the answers they show, dimmed.
                engine::realign_onto(&done.text, &done.results, text, &self.results)
            };
            self.results_text = text.clone();
        }
    }

    fn touched(&mut self) {
        self.dirty_since.get_or_insert_with(Instant::now);
    }

    fn sheet_switched(&mut self) {
        self.preview = None;
        self.highlighted = None;
        self.popup = None;
        self.copied = None;
        // Another sheet's answers mustn't show against this one's lines.
        self.results.clear();
        self.results_text.clear();
        self.results_exact = false;
        self.focus_editor = true;
        self.evaluate();
        self.touched();
    }

    fn apply(&mut self, action: SheetAction) {
        match action {
            SheetAction::Select(i) => self.store.select(i),
            SheetAction::New => {
                let grouped = self.sync.grouped();
                if !self.try_new_page(if grouped { Some(None) } else { None }) {
                    return;
                }
                if grouped {
                    let id = self.store.sheets[self.store.active].id.clone();
                    self.sync.set_in_set(&id, self.side_scope != SidePass::Here);
                }
            }
            SheetAction::Delete(i) => {
                if let Some(sheet) = self.store.sheets.get(i) {
                    self.pending_delete = Some(PendingDelete::Page(sheet.id.clone()));
                    self.switcher = None;
                    self.popup = None;
                }
                return;
            }
            SheetAction::NewFolderAt(parent) => {
                if let Some(id) = self.store.create_folder(parent.as_deref()) {
                    let text = self
                        .store
                        .folder_name(&id)
                        .unwrap_or_else(|| "New folder".into());
                    self.rename_folder = Some(FolderRename {
                        id,
                        text,
                        select_all: true,
                    });
                    self.switcher = None;
                    self.popup = None;
                    self.focus_editor = false;
                    self.touched();
                }
                return;
            }
            SheetAction::NewIn(parent) => {
                if !self.try_new_page(Some(parent)) {
                    return;
                }
            }
            SheetAction::MoveTo(i) => {
                if let Some(id) = self.store.sheets.get(i).map(|s| s.id.clone()) {
                    self.move_page = Some(id);
                    self.switcher = None;
                    self.popup = None;
                }
                return;
            }
            SheetAction::SyncSet(i, inside) => {
                if let Some(sheet) = self.store.sheets.get(i) {
                    let id = sheet.id.clone();
                    let title = sheet.heading();
                    self.sync.ask_set_move(&id, &title, inside);
                }
                return;
            }
            SheetAction::ToggleFolder(id) => {
                self.store.toggle_folder(&id);
                self.touched();
                return;
            }
            SheetAction::RenameFolder(id) => {
                let text = self.store.folder_name(&id).unwrap_or_default();
                self.rename_folder = Some(FolderRename {
                    id,
                    text,
                    select_all: true,
                });
                self.switcher = None;
                self.popup = None;
                self.focus_editor = false;
                return;
            }
            SheetAction::DeleteFolder(id) => {
                self.pending_delete = Some(PendingDelete::Folder(id));
                self.switcher = None;
                self.popup = None;
                return;
            }
            SheetAction::Move(i, step) => {
                self.store.select(i);
                self.store.move_active(step);
            }
            SheetAction::Copy(i) => {
                if self.refuse_locked(i) {
                    return;
                }
                self.copy_with(i, engine::with_answers, "Page copied with answers");
                return;
            }
            SheetAction::Share(i) => {
                if self.refuse_locked(i) {
                    return;
                }
                let link = omacus_engine::share::link(&self.store.sheets[i].text);
                let note = match link.len() {
                    n if n > 8000 => " (long: some apps may cut it off)",
                    n if n > 2000 => " (fine for chat; some email and SMS may cut it)",
                    _ => "",
                };
                self.copy = None;
                self.toast = Some(Toast::info(format!(
                    "Share link copied, {} characters{note}",
                    link.len()
                )));
                self.ctx.copy_text(link);
                return;
            }
            SheetAction::CopyMarkdown(i) => {
                if self.refuse_locked(i) {
                    return;
                }
                self.copy_with(i, engine::markdown_table, "Page copied as a Markdown table");
                return;
            }
            SheetAction::Handle(i) => {
                if let Some(sheet) = self.store.sheets.get(i) {
                    self.handle_edit = Some(HandleEdit {
                        id: sheet.id.clone(),
                        buffer: sheet.handle.clone(),
                        error: None,
                        focus: true,
                    });
                    self.popup = None;
                    self.focus_editor = false;
                }
                return;
            }
            SheetAction::Find(i) => {
                self.apply(SheetAction::Select(i));
                self.page_find.open = true;
                self.page_find.focus = true;
                self.page_find.reveal = true;
                self.page_preview = false;
                self.focus_editor = false;
                return;
            }
            SheetAction::Rename => {
                self.rename_at = Some(self.store.current().cursor);
                self.focus_editor = false;
                self.popup = None;
                return;
            }
            SheetAction::Preview => {
                if self
                    .store
                    .concealed(&self.store.sheets[self.store.active].id)
                {
                    self.toast = Some(Toast::info("Unlock this page to preview or print it."));
                    return;
                }
                self.page_preview = !self.page_preview;
                self.popup = None;
                if !self.page_preview {
                    self.focus_editor = true;
                }
                return;
            }
            SheetAction::LockPage(i) => {
                if let Some(id) = self.store.sheets.get(i).map(|s| s.id.clone()) {
                    self.open_lock(LockAsk::CreatePage(id));
                }
                return;
            }
            SheetAction::LockFolder(id) => {
                self.open_lock(LockAsk::CreateFolder(id));
                return;
            }
            SheetAction::UnlockFolder(id) => {
                self.open_lock(LockAsk::UnlockFolder(id));
                return;
            }
            SheetAction::ChangePage(i) => {
                if let Some(id) = self.store.sheets.get(i).map(|s| s.id.clone()) {
                    self.open_lock(LockAsk::ChangePage(id));
                }
                return;
            }
            SheetAction::ChangeFolder(id) => {
                self.open_lock(LockAsk::ChangeFolder(id));
                return;
            }
            SheetAction::RemovePage(i) => {
                if let Some(id) = self.store.sheets.get(i).map(|s| s.id.clone()) {
                    self.open_lock(LockAsk::RemovePage(id));
                }
                return;
            }
            SheetAction::RemoveFolder(id) => {
                self.open_lock(LockAsk::RemoveFolder(id));
                return;
            }
            SheetAction::LockNow => {
                self.lock_everything();
                return;
            }
        }
        self.sheet_switched();
    }

    /// `None` is a page in the open page's folder. `Some` is an explicit folder
    /// (`Some(None)` is the root). `false` when a locked folder has to be opened first.
    fn try_new_page(&mut self, parent: Option<Option<String>>) -> bool {
        let created = match &parent {
            None => self.store.new_sheet(""),
            Some(folder) => self.store.new_sheet_in(folder.as_deref(), ""),
        };
        if created {
            return true;
        }
        let folder = match parent {
            None => self
                .store
                .sheets
                .get(self.store.active)
                .and_then(|s| self.store.folder_of(&s.id)),
            Some(folder) => folder,
        };
        if let Some(id) = self.store.needs_unlock(folder.as_deref()) {
            self.pending_new = Some(id.clone());
            self.open_lock(LockAsk::UnlockFolder(id));
            self.toast = Some(Toast::info("Unlock the folder before adding a page."));
        }
        false
    }

    fn refuse_locked(&mut self, i: usize) -> bool {
        let locked = self
            .store
            .sheets
            .get(i)
            .is_some_and(|s| self.store.concealed(&s.id));
        if locked {
            self.toast = Some(Toast::info("Unlock this page first."));
        }
        locked
    }

    fn open_lock(&mut self, ask: LockAsk) {
        self.lock_ask = Some(ask);
        self.lock_password.clear();
        self.lock_confirm.clear();
        self.lock_current.clear();
        self.lock_error.clear();
        self.lock_focus = true;
        self.focus_editor = false;
        self.switcher = None;
        self.popup = None;
    }

    fn lock_everything(&mut self) {
        self.store.lock_now();
        self.gate_password.clear();
        self.gate_error.clear();
        self.page_preview = false;
        self.save();
        self.sheet_switched();
        self.toast = Some(Toast::info("Locked"));
        self.last_input = Instant::now();
    }

    fn page_menu(&self, i: usize) -> PageMenu {
        let id = self
            .store
            .sheets
            .get(i)
            .map(|s| s.id.as_str())
            .unwrap_or("");
        PageMenu {
            covered: self.store.folder_covers_page(id),
            lock: self.store.page_lock(id),
        }
    }

    /// Move a page or folder. A closed locked folder refuses plaintext dropped into it.
    fn place_page(&mut self, id: &str, spot: Place) {
        let folder = match &spot {
            Place::Into(folder) => Some(Some(folder.clone())),
            Place::RootEnd => Some(None),
            _ => None,
        };
        let into_locked = match &spot {
            Place::Into(folder) => self.store.folder_lock(folder) == Some(true),
            _ => false,
        };
        if self.store.place(id, spot) {
            if let Some(folder) = folder {
                self.sync.set_place(id, folder.as_deref());
            }
            self.touched();
        } else if into_locked {
            self.toast = Some(Toast::info(
                "Unlock the folder before moving a page into it.",
            ));
        }
    }

    fn submit_lock(&mut self) {
        let Some(ask) = self.lock_ask.clone() else {
            return;
        };
        let mismatch = "Those passwords don't match.";
        let result = match &ask {
            LockAsk::CreatePage(id) => {
                if self.lock_password != self.lock_confirm {
                    Err(mismatch.into())
                } else {
                    self.store.lock_page(id, &self.lock_password)
                }
            }
            LockAsk::CreateFolder(id) => {
                if self.lock_password != self.lock_confirm {
                    Err(mismatch.into())
                } else {
                    self.store.lock_folder(id, &self.lock_password)
                }
            }
            LockAsk::UnlockFolder(id) => self.store.unlock_folder(id, &self.lock_password),
            LockAsk::ChangePage(id) => {
                if self.lock_password != self.lock_confirm {
                    Err(mismatch.into())
                } else {
                    self.store
                        .change_page_password(id, &self.lock_current, &self.lock_password)
                }
            }
            LockAsk::ChangeFolder(id) => {
                if self.lock_password != self.lock_confirm {
                    Err(mismatch.into())
                } else {
                    self.store
                        .change_folder_password(id, &self.lock_current, &self.lock_password)
                }
            }
            LockAsk::RemovePage(id) => self.store.remove_page_lock(id, &self.lock_password),
            LockAsk::RemoveFolder(id) => self.store.remove_folder_lock(id),
        };
        match result {
            Ok(()) => {
                let created = matches!(ask, LockAsk::CreatePage(_) | LockAsk::CreateFolder(_));
                if created {
                    self.lock_ask = None;
                    self.lock_everything();
                    return;
                }
                let unlocked = matches!(ask, LockAsk::UnlockFolder(_));
                let folder = self.pending_new.clone();
                self.lock_ask = None;
                self.focus_editor = true;
                if unlocked && let Some(id) = folder {
                    self.pending_new = None;
                    self.store.new_sheet_in(Some(&id), "");
                }
                self.sheet_switched();
                self.touched();
            }
            Err(e) => self.lock_error = e,
        }
    }

    fn submit_gate(&mut self) {
        let id = self.store.sheets[self.store.active].id.clone();
        match self.store.unlock_page(&id, &self.gate_password) {
            Ok(()) => {
                self.gate_password.clear();
                self.gate_error.clear();
                self.focus_editor = true;
                self.last_input = Instant::now();
                self.sheet_switched();
            }
            Err(e) => self.gate_error = e,
        }
    }

    fn handle_background_updates(&mut self, ctx: &egui::Context) {
        let busy = ctx.input(|i| {
            i.pointer.any_pressed()
                || i.pointer.delta() != egui::Vec2::ZERO
                || i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key { pressed: true, .. }
                            | egui::Event::Text(_)
                            | egui::Event::PointerMoved(_)
                    )
                })
        });
        if busy {
            self.last_input = Instant::now();
        }
        let minutes = self.settings.lock_minutes;
        if minutes > 0
            && self.store.any_unlocked()
            && self.last_input.elapsed() >= Duration::from_secs(u64::from(minutes) * 60)
        {
            self.lock_everything();
        }
        let system_dark = is_system_dark(ctx);
        if self.theme_changed.swap(false, Ordering::Relaxed) || system_dark != self.system_dark {
            self.system_dark = system_dark;
            self.reload_theme(ctx);
        }
        // Both are no-ops unless their schedule is due (rates every 12 hours, updates every 4).
        let repaint = ctx.clone();
        self.rates
            .refresh_if_stale(move || repaint.request_repaint());
        let repaint = ctx.clone();
        self.updates.check_if_due(move || repaint.request_repaint());

        // Share links from the command line, macOS, or a paste.
        for text in crate::links::take() {
            let new = self.store.open(&text);
            self.toast = Some(Toast::info(if new {
                "Opened the shared page"
            } else {
                "You already have this page; switched to it"
            }));
            self.sheet_switched();
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }

        let v = self.rates.version();
        // Re-evaluate when fresh rates land, and every minute so `now` stays current.
        if v != self.rates_seen || self.evaluated_at.elapsed() > Duration::from_secs(60) {
            self.rates_seen = v;
            self.evaluate();
        }
        self.sync_with_other_windows(ctx);
        self.take_copy(ctx);
        if self.store.has_unsaved() {
            let since = *self.dirty_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= SAVE_DELAY {
                self.save();
                self.dirty_since = None;
            } else {
                ctx.request_repaint_after(SAVE_DELAY);
            }
        }
        let name = self
            .preview
            .as_ref()
            .and_then(|id| self.trash.iter().find(|t| &t.id == id))
            .map(|t| t.title.clone())
            .unwrap_or_else(|| self.store.sheets[self.store.active].title());
        let title = format!("Omacus — {name}");
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        ctx.request_repaint_after(Duration::from_secs(60));
    }

    /// Keys are consumed here, before the editor sees them.
    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.reset_asked || self.backup_to_restore.is_some() {
            return;
        }
        // The password dialog wants the keystrokes, including Esc to close.
        if self.lock_ask.is_some() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.lock_ask = None;
                self.pending_new = None;
                self.focus_editor = true;
            }
            return;
        }
        let chords = ctx.input_mut(|i| {
            if !self.pending_navigation.is_empty() {
                i.events.splice(..0, self.pending_navigation.drain(..));
            }
            if let Some(at) = page_input_boundary(&i.events, self.switcher.is_some()) {
                self.pending_navigation =
                    i.events.extract_if(at.., |e| page_key_event(e)).collect();
            }
            take_chords(&mut i.events)
        });
        if !self.pending_navigation.is_empty() {
            ctx.request_discard("Finish typing on the previous page");
            if !ctx.will_discard() {
                ctx.request_repaint();
            }
        }
        let mut toggle_switcher = false;
        let mut prev_sheet = false;
        let mut next_sheet = false;
        let mut quit = false;
        let mut dismiss = false;
        let mut open_settings = false;
        let mut toggle_answers = false;
        let mut toggle_preview = false;
        for chord in chords {
            match chord {
                Shortcut::FindPage if self.help == Some(help::Tab::Keyboard) => {
                    ctx.memory_mut(|m| m.request_focus(help::shortcut_search_id()));
                }
                Shortcut::FindPage => {
                    self.side_drawer = false;
                    self.page_find.open = true;
                    self.page_find.focus = true;
                    self.page_find.reveal = true;
                    self.page_preview = false;
                    self.popup = None;
                    self.focus_editor = false;
                }
                Shortcut::ToggleSwitcher => toggle_switcher = true,
                Shortcut::PrevSheet => prev_sheet = true,
                Shortcut::NextSheet => next_sheet = true,
                Shortcut::Quit => quit = true,
                Shortcut::Dismiss => dismiss = true,
                Shortcut::Settings => open_settings = true,
                Shortcut::ToggleAnswers => toggle_answers = true,
                Shortcut::Preview => toggle_preview = true,
            }
        }
        if quit {
            self.store.lock_now();
            self.save();
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        let toggle_help = ctx.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::F1) || i.consume_key(Modifiers::COMMAND, Key::Slash)
        });
        if toggle_help {
            self.toggle_help();
        }
        if open_settings {
            if matches!(self.help, Some(help::Tab::Settings | help::Tab::Appearance)) {
                self.dismiss_sync_window();
            } else {
                self.open_settings();
            }
        }
        if toggle_answers {
            self.settings.hide_answers = !self.settings.hide_answers;
            self.persist_settings();
            self.toast = Some(Toast::info(if self.settings.hide_answers {
                "Answers sit after each line"
            } else {
                "Answers are in the column"
            }));
        }
        if toggle_preview {
            self.page_preview = !self.page_preview;
            self.popup = None;
            if !self.page_preview {
                self.focus_editor = true;
            }
        }
        if toggle_switcher {
            self.switcher = match self.switcher {
                Some(_) => None,
                None => Some(Switcher::default()),
            };
            self.help = None;
            self.popup = None;
            self.pending_delete = None;
            // Opening or closing must not call `request_focus`. That interrupts
            // IME, and on Wayland the compositor then drops the key release, so
            // winit's repeat timer never stops.
            self.focus_editor = false;
        }
        if prev_sheet {
            self.apply_shortcut(self.cycle_action(-1));
        }
        if next_sheet {
            self.apply_shortcut(self.cycle_action(1));
        }
        if dismiss && self.page_find.open && self.help.is_none() && self.switcher.is_none() {
            self.page_find.open = false;
            self.focus_editor = true;
            return;
        }
        if dismiss && ctx.memory(|m| m.has_focus(egui::Id::unique("side-page-search"))) {
            self.side_query.clear();
            self.focus_editor = true;
            return;
        }
        let closed_switcher = dismiss && self.switcher.is_some();
        if closed_switcher {
            self.switcher = None;
            self.focus_editor = false;
        }
        if self.switcher.is_some() || toggle_switcher || closed_switcher {
            if self.switcher.is_some() {
                self.refresh_trash(false);
            }
            let jump = ctx.input_mut(|i| {
                let mut after = i
                    .events
                    .iter()
                    .position(switcher_confirm)
                    .map(|index| i.events.split_off(index + 1))
                    .unwrap_or_default();
                let jump = self.switcher_keys(take_switcher_edits(&mut i.events));
                if !matches!(jump, Some(Jump::Sheet(_))) {
                    take_switcher_edits(&mut after);
                }
                i.events.append(&mut after);
                jump
            });
            match jump {
                Some(Jump::Sheet(i)) => self.apply_shortcut(SheetAction::Select(i)),
                Some(jump) => {
                    self.follow(jump);
                    return;
                }
                None => return,
            }
        }
        if self.move_page.is_some() {
            if dismiss {
                self.move_page = None;
                self.focus_editor = true;
            }
            return;
        }
        if self.rename_folder.is_some() {
            // Leave text, paste, arrows, and selection keys for the text field.
            // Enter and Escape are the only keys this dialog handles itself.
            let key = ctx.input_mut(|i| take_name_field_key(&mut i.events));
            if dismiss || key == Some(NameFieldKey::Cancel) {
                self.rename_folder = None;
                self.rename_folder_commit = false;
                self.focus_editor = true;
            } else if key == Some(NameFieldKey::Confirm) {
                self.rename_folder_commit = true;
            }
            return;
        }
        if self.trash_purge.is_some() {
            if dismiss {
                self.trash_purge = None;
            }
            return;
        }
        if self.handle_edit.is_some() {
            let key = ctx.input_mut(|i| take_name_field_key(&mut i.events));
            if dismiss || key == Some(NameFieldKey::Cancel) {
                self.handle_edit = None;
                self.handle_commit = false;
                self.focus_editor = true;
            } else if key == Some(NameFieldKey::Confirm) {
                self.handle_commit = true;
            }
            return;
        }
        if self.pending_delete.is_some() {
            let confirm = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
            if dismiss {
                self.pending_delete = None;
                self.focus_editor = true;
            } else if confirm {
                self.commit_delete();
            }
            return;
        }
        if self.pending_export.is_some() {
            let confirm = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
            if dismiss {
                self.pending_export = None;
                self.focus_editor = true;
            } else if confirm {
                self.commit_export();
            }
            return;
        }
        if self.update_open {
            if dismiss && self.updates.state() != State::Installing {
                self.update_open = false;
                self.focus_editor = true;
            }
            return;
        }
        if self.help.is_some() {
            if dismiss {
                if egui::Popup::is_any_open(ctx) {
                    egui::Popup::close_all(ctx);
                } else if help::compact(ctx.content_rect().size())
                    && !self.sync.frozen()
                    && let Some(parent) = self.help.and_then(|tab| tab.back(true))
                {
                    self.help = Some(parent);
                } else {
                    self.dismiss_sync_window();
                }
            }
            return;
        }
        if self.side_drawer && dismiss {
            self.toggle_sidebar(ctx);
            return;
        }
        if self.page_preview && dismiss {
            self.page_preview = false;
            self.focus_editor = true;
            return;
        }

        if self.rename.is_some() {
            let key = ctx.input_mut(|i| take_name_field_key(&mut i.events));
            if dismiss || key == Some(NameFieldKey::Cancel) {
                self.rename = None;
                self.focus_editor = true;
            } else if key == Some(NameFieldKey::Confirm) {
                self.rename_commit = true;
            }
            // Editing keys stay in the queue for the text field.
            return;
        }
        if self.ref_prompt.is_some() && dismiss {
            self.ref_prompt = None;
            self.ref_dismissed = true;
            self.focus_editor = true;
            return;
        }
        if self.rename.is_none() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F2)) {
            self.rename_at = Some(self.store.current().cursor);
            self.focus_editor = false;
            self.popup = None;
        }

        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;

        // Ctrl+Space (Control on every platform, so macOS Spotlight keeps ⌘Space)
        // opens suggestions on purpose. Enter accepts only that popup.
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Space)) {
            self.open_completion(true);
        }

        if let Some(popup) = &mut self.popup {
            let explicit = popup.explicit;
            let (tab, enter, up, down) = ctx.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::Tab),
                    // Enter stays a newline unless the popup was opened on purpose,
                    // so `3 km in⏎` does not become `inch`.
                    explicit && i.consume_key(Modifiers::NONE, Key::Enter),
                    i.consume_key(Modifiers::NONE, Key::ArrowUp),
                    i.consume_key(Modifiers::NONE, Key::ArrowDown),
                )
            });
            let close = dismiss;
            let n = popup.items.len();
            if up {
                popup.selected = (popup.selected + n - 1) % n;
            }
            if down {
                popup.selected = (popup.selected + 1) % n;
            }
            if close {
                self.popup = None;
            } else if tab || enter {
                let pick = popup.selected;
                self.accept_completion(pick);
            }
        }

        let mut action = None;
        let (copy_last, sidebar) = ctx.input_mut(|i| {
            if i.consume_key(cmd_shift, Key::S) {
                action = Some(SheetAction::Copy(self.store.active));
            }
            if i.consume_key(cmd_shift, Key::M) {
                action = Some(SheetAction::CopyMarkdown(self.store.active));
            }
            if i.consume_key(cmd_shift, Key::L) {
                action = Some(SheetAction::Share(self.store.active));
            }
            // A pasted share link opens its sheet instead of landing as text.
            i.events.retain(|e| match e {
                egui::Event::Paste(text) if omacus_engine::share::is_link(text) => {
                    crate::links::push(omacus_engine::share::decode(text).unwrap_or_default());
                    false
                }
                _ => true,
            });
            if i.consume_key(cmd, Key::N) {
                action = Some(SheetAction::New);
            }
            if i.consume_key(cmd_shift, Key::Tab) || i.consume_key(cmd, Key::PageUp) {
                action = Some(self.cycle_action(-1));
            }
            if i.consume_key(cmd, Key::Tab) || i.consume_key(cmd, Key::PageDown) {
                action = Some(self.cycle_action(1));
            }
            if i.consume_key(Modifiers::ALT, Key::ArrowUp) {
                action = Some(SheetAction::Move(self.store.active, -1));
            }
            if i.consume_key(Modifiers::ALT, Key::ArrowDown) {
                action = Some(SheetAction::Move(self.store.active, 1));
            }
            // Ctrl+Delete is "delete the next word" in the editor; deleting a whole
            // sheet takes Shift too.
            if i.consume_key(cmd_shift, Key::Delete) {
                action = Some(SheetAction::Delete(self.store.active));
            }
            for (n, key) in PAGE_KEYS.into_iter().enumerate() {
                if i.consume_key(cmd, key) {
                    action = Some(SheetAction::Select(n));
                }
            }
            (i.consume_key(cmd_shift, Key::C), i.consume_key(cmd, Key::B))
        });

        if let Some(a) = action {
            self.apply_shortcut(a);
        }
        if sidebar {
            self.toggle_sidebar(ctx);
        }
        if copy_last
            && let Some((idx, display)) = answer_to_copy(&self.results, self.results_exact, None)
        {
            ctx.copy_text(display.to_string());
            self.copied = Some((idx, Instant::now()));
            self.toast = Some(Toast::info("Answer copied"));
            ctx.request_repaint_after(COPIED_FOR);
        }
    }

    fn apply_shortcut(&mut self, action: SheetAction) {
        let navigate = matches!(action, SheetAction::Select(_) | SheetAction::New);
        if navigate {
            self.side_drawer = false;
        }
        self.apply(action);
        if !navigate || !self.focus_editor || self.switcher.is_some() || self.naming() {
            return;
        }
        let page = &self.store.sheets[self.store.active];
        if self.page_preview || self.store.concealed(&page.id) {
            return;
        }
        let id = sheet_editor_id(&page.id);
        self.ctx.memory_mut(|m| {
            if !m.has_focus(id) {
                m.request_focus(id);
            }
        });
    }

    /// Open suggestions for the word at the caret. `explicit` is Ctrl+Space:
    /// Enter then accepts. Typing opens the same list without that.
    fn open_completion(&mut self, explicit: bool) {
        let cursor = self.store.current().cursor;
        let text = self.store.current().text.clone();
        let Some((start, word)) = complete::word_before(&text, cursor) else {
            return;
        };
        let items = complete::suggest(&word, &self.vars);
        if items.is_empty() {
            return;
        }
        let (anchor, anchored, selected) = match &self.popup {
            Some(popup) if popup.end == cursor => (popup.anchor, popup.anchored, popup.selected),
            _ => (Pos2::ZERO, false, 0),
        };
        self.popup = Some(Popup {
            start,
            end: cursor,
            selected: selected.min(items.len() - 1),
            items,
            anchor,
            anchored,
            explicit,
        });
    }

    fn commit_delete(&mut self) {
        match self.pending_delete.take() {
            Some(PendingDelete::Page(id)) => {
                let Some(i) = self.store.idx(&id) else {
                    self.focus_editor = true;
                    return;
                };
                let title = self.store.sheets[i].title();
                self.store.delete(i);
                self.sync.delete_page(&id);
                self.trash_at = None;
                self.toast = Some(Toast::undo(format!("Deleted \u{201c}{title}\u{201d}")));
                self.sheet_switched();
            }
            Some(PendingDelete::Folder(id)) => {
                let pages = self.store.pages_in_folder(&id);
                let Some(name) = self.store.delete_folder(&id) else {
                    return;
                };
                for page in pages {
                    self.sync.delete_page(&page);
                }
                self.trash_at = None;
                self.toast = Some(Toast::undo(format!("Deleted \u{201c}{name}\u{201d}")));
                self.sheet_switched();
            }
            None => {}
        }
    }

    fn restore_trashed(&mut self, id: &str) {
        if let Some(title) = self.store.restore(id) {
            if let Some(sheet) = self.store.sheets.iter().find(|sheet| sheet.id == id) {
                self.sync.restore_page(id, sheet.stored());
            }
            self.trash_at = None;
            self.toast = Some(Toast::info(format!("Restored \u{201c}{title}\u{201d}")));
            self.sheet_switched();
        }
    }

    /// Open a deleted sheet to read. Restoring is a separate button.
    fn open_preview(&mut self, id: String) {
        self.refresh_trash(true);
        if self.trash.iter().any(|t| t.id == id) {
            self.preview = Some(id);
            self.popup = None;
            self.focus_editor = false;
        }
    }

    fn current_preview(&mut self) -> Option<Trashed> {
        let id = self.preview.clone()?;
        self.refresh_trash(false);
        match self.trash.iter().find(|t| t.id == id).cloned() {
            Some(item) => Some(item),
            None => {
                self.preview = None;
                None
            }
        }
    }

    fn purge_trashed(&mut self, target: TrashPurge) {
        let (ids, success) = match target {
            TrashPurge::Page(id) => {
                let title = self
                    .trash
                    .iter()
                    .find(|item| item.id == id)
                    .map(|item| item.title.as_str())
                    .unwrap_or("page");
                (vec![id], format!("Deleted “{title}” forever"))
            }
            TrashPurge::All(ids) => (ids, "Deleted the selected pages forever".to_string()),
        };
        let mut failed = false;
        for id in ids {
            if self.store.purge(&id) {
                if self.preview.as_deref() == Some(id.as_str()) {
                    self.preview = None;
                    self.focus_editor = true;
                }
            } else {
                failed = true;
            }
        }
        self.refresh_trash(true);
        self.toast = Some(if failed {
            Toast::error("Couldn't delete every selected page. Try again.".to_string())
        } else {
            Toast::info(success)
        });
    }

    fn refresh_trash(&mut self, force: bool) {
        let stale = force || self.trash_at.is_none_or(|t| t.elapsed() >= TRASH_REFRESH);
        if stale {
            self.trash = self.store.trashed();
            self.trash_at = Some(Instant::now());
        }
    }

    fn cycle_action(&self, step: isize) -> SheetAction {
        let n = self.store.sheets.len() as isize;
        SheetAction::Select((self.store.active as isize + step).rem_euclid(n) as usize)
    }

    fn accept_completion(&mut self, pick: usize) {
        let Some(popup) = self.popup.take() else {
            return;
        };
        let Some(item) = popup.items.get(pick).cloned() else {
            return;
        };
        let sheet = self.store.current();
        let chars: Vec<char> = sheet.text.chars().collect();
        let mut text: String = chars[..popup.start].iter().collect();
        text.push_str(&item.text);
        text.extend(&chars[popup.end.min(chars.len())..]);
        sheet.text = text;
        sheet.mark_dirty();
        let cursor = popup.start + item.text.chars().count();
        self.pending_cursor = Some(cursor);
        if item.kind == "page" {
            let pages = self.page_catalog(false);
            let text = self.store.current().text.clone();
            if let Some(next) = engine::xref::at_picks(&self.engine, &text, cursor, &pages) {
                self.popup = Some(Popup {
                    start: next.start,
                    end: cursor,
                    items: next.items,
                    selected: 0,
                    anchor: Pos2::ZERO,
                    anchored: false,
                    explicit: true,
                });
            }
        }
        self.evaluate_edit();
        self.touched();
    }

    fn take_screenshot(&mut self, ctx: &egui::Context) {
        let Some((path, frames)) = &mut self.screenshot else {
            return;
        };
        *frames += 1;
        // Give fonts, layout and the window size a few frames to settle.
        if *frames == 20 {
            let path = path.clone();
            let ctx2 = ctx.clone();
            ctx.request_screenshot(move |image| {
                let bytes: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
                let [w, h] = image.size;
                if let Err(e) =
                    image::save_buffer(&path, &bytes, w as u32, h as u32, image::ColorType::Rgba8)
                {
                    eprintln!("omacus: screenshot failed: {e}");
                }
                ctx2.send_viewport_cmd(ViewportCommand::Close);
                ctx2.request_repaint();
            });
        }
        ctx.request_repaint();
    }

    /// Save the window when a proof state is actually on screen, and apply a
    /// queued edit through the same save path as typing.
    fn e2e_frame(&mut self, ctx: &egui::Context) {
        if self.e2e_shots.is_none() && std::env::var_os("OMACUS_E2E_STATUS").is_none() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(50));
        // A new phone shows "List changed" until Got it. The proof taps that
        // so the settled chip is Live, the same as a person closing the note.
        if self.sync.screen == sync::Screen::Closed && !self.sync.list_note_text().is_empty() {
            self.sync.ack_list();
        }
        self.e2e_write_status();
        self.e2e_apply_edit();
        self.e2e_note_seen();
        self.e2e_capture(ctx);
        self.e2e_auto();
        self.e2e_make_invite();
    }

    fn e2e_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for entry in self.store.side_entries() {
            match entry.kind {
                crate::sheets::SideKind::Folder { name, .. } => {
                    lines.push(format!("folder:{name}"));
                }
                crate::sheets::SideKind::Page { id } => {
                    let heading = self
                        .store
                        .sheets
                        .iter()
                        .find(|sheet| sheet.id == id)
                        .map(|sheet| sheet.heading())
                        .unwrap_or_default();
                    lines.push(format!("page:{heading}"));
                }
            }
        }
        for item in &self.trash {
            lines.push(format!("trash:{}", item.title));
        }
        lines
    }

    fn e2e_write_status(&mut self) {
        let Ok(path) = std::env::var("OMACUS_E2E_STATUS") else {
            return;
        };
        let lines = self.e2e_lines();
        let chip = self.sync.chip(Instant::now()).label().unwrap_or("");
        let theme = self.settings.theme.as_str();
        let screen = format!("{:?}", self.sync.screen);
        let sig = format!(
            "{screen}|{chip}|{theme}|{}|{}|{}",
            self.settings.hide_answers,
            self.settings.lock_minutes,
            lines.join(",")
        );
        if sig == self.e2e_status_sig {
            return;
        }
        self.e2e_status_sig = sig;
        let body = serde_json::json!({
            "screen": screen,
            "chip": chip,
            "theme": theme,
            "hideAnswers": self.settings.hide_answers,
            "lockMinutes": self.settings.lock_minutes,
            "lines": lines,
            "live": self.sync.socket_live(),
        });
        let _ = std::fs::write(path, body.to_string());
    }

    fn e2e_apply_edit(&mut self) {
        if self.e2e_edit_done {
            return;
        }
        if let Some(dir) = &self.e2e_shots
            && !dir.join("live-dusk.png").exists()
        {
            return;
        }
        let Ok(path) = std::env::var("OMACUS_E2E_EDIT") else {
            return;
        };
        if !std::path::Path::new(&path).exists() {
            return;
        }
        let Ok(body) = std::fs::read_to_string(&path) else {
            return;
        };
        let Some((id, text)) = body.split_once('\n') else {
            return;
        };
        let id = id.trim();
        if id.is_empty() {
            return;
        }
        if let Some(sheet) = self.store.sheets.iter_mut().find(|sheet| sheet.id == id) {
            sheet.text = text.to_string();
            sheet.mark_dirty();
        }
        self.sync.note_edit(id, text);
        self.sync_poll = Instant::now();
        self.e2e_edit_done = true;
        if let Ok(out) = std::env::var("OMACUS_E2E_EDIT_AT") {
            let ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_millis())
                .unwrap_or(0);
            let _ = std::fs::write(out, ms.to_string());
        }
    }

    fn e2e_note_seen(&mut self) {
        if self.e2e_seen {
            return;
        }
        let Ok(path) = std::env::var("OMACUS_E2E_WAIT") else {
            return;
        };
        let Ok(needle) = std::fs::read_to_string(path) else {
            return;
        };
        let needle = needle.trim();
        if needle.is_empty() {
            return;
        }
        let found = self
            .store
            .sheets
            .iter()
            .any(|sheet| sheet.text.contains(needle) || sheet.heading().contains(needle));
        if !found {
            return;
        }
        self.e2e_seen = true;
        if let Ok(out) = std::env::var("OMACUS_E2E_SEEN_AT") {
            let ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_millis())
                .unwrap_or(0);
            let _ = std::fs::write(out, ms.to_string());
        }
    }

    fn e2e_capture(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.e2e_shots.clone() else {
            return;
        };
        if self.e2e_shot_pending {
            let arrived = self
                .e2e_shot_name
                .as_ref()
                .is_some_and(|name| dir.join(name).exists());
            if !arrived {
                return;
            }
            self.e2e_shot_pending = false;
            self.e2e_shot_name = None;
        }
        let _ = std::fs::create_dir_all(&dir);
        let live = self.sync.chip(Instant::now()) == sync::Chip::Live;
        let closed = self.sync.screen == sync::Screen::Closed;
        let theme = self.settings.theme.as_str();
        let settings = std::env::var("OMACUS_E2E_SETTINGS").ok().as_deref() == Some("1");
        let name = if self.sync.screen == sync::Screen::Waiting && !dir.join("waiting.png").exists()
        {
            Some("waiting.png")
        } else if self.sync.screen == sync::Screen::Match && !dir.join("match.png").exists() {
            Some("match.png")
        } else if self.sync.screen == sync::Screen::Approve && !dir.join("approve.png").exists() {
            Some("approve.png")
        } else if live && closed && theme == "dusk" && !dir.join("live-dusk.png").exists() {
            self.help = None;
            Some("live-dusk.png")
        } else if settings
            && dir.join("live-dusk.png").exists()
            && !dir.join("settings-dusk.png").exists()
        {
            self.help = Some(help::Tab::Settings);
            Some("settings-dusk.png")
        } else if live && closed && theme == "light" && !dir.join("live-light.png").exists() {
            self.help = None;
            Some("live-light.png")
        } else if settings
            && dir.join("live-light.png").exists()
            && !dir.join("settings-light.png").exists()
        {
            self.help = Some(help::Tab::Settings);
            Some("settings-light.png")
        } else {
            None
        };
        let Some(name) = name else {
            self.e2e_hold = 0;
            return;
        };
        if dir.join(name).exists() {
            return;
        }
        self.e2e_hold += 1;
        if self.e2e_hold < 8 {
            return;
        }
        self.e2e_hold = 0;
        self.e2e_shot_pending = true;
        self.e2e_shot_name = Some(name.to_string());
        let path = dir.join(name);
        let ctx2 = ctx.clone();
        ctx.request_screenshot(move |image| {
            let bytes: Vec<u8> = image
                .pixels
                .iter()
                .flat_map(|color| color.to_array())
                .collect();
            let [w, h] = image.size;
            if let Err(error) =
                image::save_buffer(&path, &bytes, w as u32, h as u32, image::ColorType::Rgba8)
            {
                eprintln!("omacus: screenshot failed: {error}");
            }
            ctx2.request_repaint();
        });
    }

    fn e2e_auto(&mut self) {
        if self.e2e_auto_done {
            return;
        }
        let Some(dir) = &self.e2e_shots else {
            return;
        };
        if self.e2e_auto == "accept"
            && dir.join("match.png").exists()
            && self.sync.screen == sync::Screen::Match
        {
            self.sync.ask(sync::Work::AcceptMatch);
            self.e2e_auto_done = true;
        }
        if self.e2e_auto == "approve"
            && dir.join("approve.png").exists()
            && self.sync.screen == sync::Screen::Approve
        {
            self.sync.ask(sync::Work::Approve);
            self.e2e_auto_done = true;
        }
    }

    /// After the parity shots, a flag file asks this window for one invite.
    /// The code is written to a file and the screen closes again, so a waiting
    /// phone can be approved from this window.
    fn e2e_make_invite(&mut self) {
        if self.e2e_invited {
            return;
        }
        let Ok(flag) = std::env::var("OMACUS_E2E_MAKE_INVITE") else {
            return;
        };
        if !std::path::Path::new(&flag).exists() {
            return;
        }
        let Ok(path) = std::env::var("OMACUS_E2E_INVITE_FILE") else {
            return;
        };
        if self.sync.screen == sync::Screen::Invite && !self.sync.invite_code().is_empty() {
            let mut code = self.sync.invite_code().to_string();
            if e2e_write_secret(std::path::Path::new(&path), &code) {
                self.sync.done();
                self.e2e_invited = true;
            }
            code.zeroize();
            return;
        }
        if self.sync.screen != sync::Screen::Closed
            || self.sync.chip(Instant::now()) != sync::Chip::Live
        {
            return;
        }
        if self.sync.start_invite().is_err() {
            return;
        }
        let mut code = self.sync.invite_code().to_string();
        if e2e_write_secret(std::path::Path::new(&path), &code) {
            self.sync.done();
            self.e2e_invited = true;
        }
        code.zeroize();
    }

    fn toggle_help(&mut self) {
        if self.help.is_some() {
            self.dismiss_sync_window();
            return;
        }
        self.help = Some(help::Tab::default());
        self.popup = None;
        self.focus_editor = false;
    }

    fn open_settings(&mut self) {
        self.help = Some(help::Tab::Settings);
        self.switcher = None;
        self.popup = None;
        self.update_open = false;
        self.pending_delete = None;
        self.focus_editor = false;
    }

    fn persist_settings(&mut self) {
        if let Err(e) = settings::save(&self.settings) {
            self.toast = Some(Toast::error(format!("Couldn't save settings: {e}")));
        }
    }

    fn export_everything(&mut self) {
        let Some(root) = self.store.library_root() else {
            self.toast = Some(Toast::error("No folder for pages.".to_string()));
            return;
        };
        let mut dialog = rfd::FileDialog::new()
            .set_title("Export everything")
            .set_file_name("omacus-backup.zip")
            .add_filter("Zip", &["zip"]);
        if let Some(dir) = &self.settings.export_dir {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.save_file() else {
            return;
        };
        if let Err(error) = self.store.save() {
            self.toast = Some(Toast::error(format!(
                "Couldn't save before exporting. {error}"
            )));
            return;
        }
        match crate::backup::export_library(&root, settings::path().as_deref(), &path) {
            Ok(n) => {
                let pages = if n == 1 { "page" } else { "pages" };
                self.toast = Some(Toast::info(format!("Exported everything ({n} {pages}).")));
            }
            Err(e) => self.toast = Some(Toast::error(e)),
        }
    }

    fn choose_backup(&mut self) {
        let mut dialog = rfd::FileDialog::new()
            .set_title("Restore backup")
            .add_filter("Omacus backup ZIP", &["zip"]);
        if let Some(dir) = &self.settings.export_dir {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file() {
            match crate::backup::Backup::read(&path) {
                Ok(backup) => self.backup_to_restore = Some(backup),
                Err(error) => self.toast = Some(Toast::error(error)),
            }
        }
    }

    fn show_restore_backup(&mut self, ctx: &egui::Context) {
        let Some(backup) = &self.backup_to_restore else {
            return;
        };
        let modal = egui::Modal::new(egui::Id::unique("restore-backup"))
            .frame(design::dialog(&self.theme))
            .backdrop_color(design::backdrop(&self.theme))
            .show(ctx, |ui| {
                ui.set_width(340.0);
                ui.label(egui::RichText::new("Replace this library?").size(theme::token::TYPE_TITLE));
                let noun = if backup.pages == 1 { "page" } else { "pages" };
                ui.label(format!("This backup contains {} {noun}. It will replace the pages, folders, Recently deleted, and settings on this computer. Sync will be off here.", backup.pages));
                ui.label("Close any other Omacus windows first. Reopen Omacus after restoring.");
                ui.add_space(theme::token::SPACE_2);
                ui.horizontal(|ui| {
                    let confirm = ui.add_enabled_ui(self.sync_job.is_none(), |ui| {
                        design::danger(ui, &self.theme, "Restore and quit").clicked()
                    }).inner;
                    let cancel = design::quiet(ui, &self.theme, "Cancel").clicked();
                    (confirm, cancel)
                }).inner
            });
        let (confirm, cancel) = modal.inner;
        if confirm {
            let result = self
                .store
                .library_root()
                .ok_or_else(|| "No folder for pages.".to_string())
                .and_then(|root| backup.restore(&root, settings::path().as_deref()));
            match result {
                Ok(()) => {
                    self.quit_without_saving = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Err(error) => {
                    self.toast = Some(Toast::error(format!(
                        "Couldn't restore the backup. {error}"
                    )))
                }
            }
            self.backup_to_restore = None;
        } else if cancel || modal.should_close() {
            self.backup_to_restore = None;
        }
    }

    fn reload_theme(&mut self, ctx: &egui::Context) {
        self.highlighted = None;
        self.theme = Theme::resolve(self.settings.theme, self.system_dark);
        apply_visuals(ctx, &self.theme);
    }

    fn show_help(&mut self, ctx: &egui::Context) {
        let Some(mut tab) = self.help else {
            self.shortcut_search = None;
            return;
        };
        if tab == help::Tab::Sync && !self.sync_tab_armed {
            if self.sync.screen == sync::Screen::Closed && self.sync.move_pending().is_none() {
                self.sync.open_entry();
            }
            self.sync_tab_armed = true;
        }
        if tab != help::Tab::Sync {
            self.sync_tab_armed = false;
        }
        let before = self.sync.screen;
        let action = help::show(
            ctx,
            &mut tab,
            &self.theme,
            &self.engine,
            &self.logo,
            &self.updates,
            &mut self.settings,
            &mut self.sync,
            &mut self.shortcut_search,
        );
        let dismissed = before != sync::Screen::Closed && self.sync.screen == sync::Screen::Closed;
        self.help = Some(tab);
        match action {
            Some(help::Action::Close) => {
                self.dismiss_sync_window();
            }
            Some(help::Action::Unlock(id)) => {
                if let Some(i) = self.store.sheets.iter().position(|sheet| sheet.id == id) {
                    self.store.select(i);
                }
                self.focus_editor = true;
            }
            Some(help::Action::OpenExamples) => {
                self.help = None;
                self.store.new_sheet(&help::examples_sheet());
                self.sheet_switched();
            }
            Some(help::Action::OpenUpdate) => {
                self.help = None;
                self.update_open = true;
            }
            Some(help::Action::SettingsChanged) => {
                self.persist_settings();
                self.reload_theme(ctx);
            }
            Some(help::Action::ExportEverything) => {
                self.export_everything();
            }
            Some(help::Action::RestoreBackup) => self.choose_backup(),
            Some(help::Action::AskReset) => self.reset_asked = true,
            None if dismissed && !self.sync.frozen() && tab == help::Tab::Sync => {
                self.dismiss_sync_window();
            }
            None => {}
        }
    }

    fn show_reset(&mut self, ctx: &egui::Context) {
        if !self.reset_asked {
            return;
        }
        let modal = egui::Modal::new(egui::Id::unique("reset-app"))
            .frame(design::dialog(&self.theme))
            .backdrop_color(design::backdrop(&self.theme))
            .show(ctx, |ui| {
                ui.set_width(340.0);
                ui.label(egui::RichText::new("Reset Omacus?").size(theme::token::TYPE_TITLE));
                ui.label("This permanently clears pages, settings, and sync from this computer. Synced copies stay on your other devices. Close any other Omacus windows first.");
                ui.add_space(theme::token::SPACE_2);
                ui.horizontal(|ui| {
                    let ready = self.sync_job.is_none();
                    let confirm = ui.add_enabled_ui(ready, |ui| {
                        design::danger(ui, &self.theme, "Reset and quit").clicked()
                    }).inner;
                    let cancel = design::quiet(ui, &self.theme, "Cancel").clicked();
                    (confirm, cancel)
                }).inner
            });
        let (confirm, cancel) = modal.inner;
        if confirm {
            let result = self.sync.clear_local_key().and_then(|()| {
                reset_local_files(
                    crate::sheets::data_root().as_deref(),
                    settings::path().as_deref(),
                )
            });
            match result {
                Ok(()) => {
                    self.quit_without_saving = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Err(error) => {
                    self.toast = Some(Toast::error(format!("Couldn't reset Omacus. {error}")))
                }
            }
            self.reset_asked = false;
        } else if cancel || modal.should_close() {
            self.reset_asked = false;
        }
    }

    /// Closing the Settings window hides the sync card. Sync that is already on
    /// keeps running. A frozen step stays up until it finishes.
    fn dismiss_sync_window(&mut self) {
        if self.sync.frozen()
            && (self.sync.screen != sync::Screen::Closed || self.sync.move_pending().is_some())
        {
            self.help = Some(help::Tab::Sync);
            self.sync_tab_armed = true;
            return;
        }
        if self.sync.screen != sync::Screen::Closed {
            self.sync.not_now();
        }
        if self.sync.move_pending().is_some() {
            self.sync.cancel_move();
        }
        self.help = None;
        self.sync_tab_armed = false;
        self.focus_editor = true;
    }

    fn open_sync_tab(&mut self) {
        if self.sync.screen == sync::Screen::Closed {
            self.sync.open_entry();
        }
        self.help = Some(help::Tab::Sync);
        self.sync_tab_armed = true;
        self.switcher = None;
        self.popup = None;
        self.update_open = false;
        self.focus_editor = false;
    }

    /// Switcher keystrokes, taken out of the event list before the sheet editor
    /// sees them. The sheet keeps keyboard focus, so the IME cursor stays put.
    fn switcher_keys(&mut self, edits: Vec<SwitcherEdit>) -> Option<Jump> {
        // The hit list is only needed to move or confirm, and only for the
        // query those keys apply to. Typing does not search.
        let mut hits: Option<Vec<Hit>> = None;
        for edit in edits {
            let outcome = {
                let sw = self.switcher.as_mut()?;
                match &edit {
                    SwitcherEdit::Type(_) | SwitcherEdit::Backspace => {
                        apply_switcher_query(&mut sw.query, &mut sw.selected, &edit);
                        SwitcherOutcome::Stay
                    }
                    SwitcherEdit::Up => SwitcherOutcome::Move(-1),
                    SwitcherEdit::Down => SwitcherOutcome::Move(1),
                    SwitcherEdit::Confirm => SwitcherOutcome::Confirm,
                    SwitcherEdit::Close => SwitcherOutcome::Close,
                }
            };
            match outcome {
                SwitcherOutcome::Stay => hits = None,
                SwitcherOutcome::Close => {
                    self.switcher = None;
                    self.focus_editor = false;
                    return None;
                }
                SwitcherOutcome::Move(step) => {
                    let n = self.switcher_hits_cached(&mut hits).len().max(1);
                    if let Some(sw) = &mut self.switcher {
                        sw.selected = (sw.selected as isize + step).rem_euclid(n as isize) as usize;
                    }
                }
                SwitcherOutcome::Confirm => {
                    let selected = self.switcher.as_ref().map(|s| s.selected).unwrap_or(0);
                    let hit = self.switcher_hits_cached(&mut hits).get(selected)?;
                    self.switcher = None;
                    self.focus_editor = false;
                    return Some(hit.jump.clone());
                }
            }
        }
        None
    }

    fn switcher_hits_cached<'a>(&self, hits: &'a mut Option<Vec<Hit>>) -> &'a [Hit] {
        hits.get_or_insert_with(|| self.switcher_hits())
    }

    fn switcher_hits(&self) -> Vec<Hit> {
        let Some(sw) = &self.switcher else {
            return Vec::new();
        };
        let titles: Vec<String> = self.store.sheets.iter().map(|s| s.title()).collect();
        let texts: Vec<&str> = self.store.sheets.iter().map(|s| s.text.as_str()).collect();
        let mut hits = Vec::new();
        if settings_command(&sw.query) {
            hits.push(Hit {
                title: "Settings".to_string(),
                jump: Jump::Settings,
                badge: "command",
            });
        }
        if new_folder_command(&sw.query) {
            hits.push(Hit {
                title: "New folder".to_string(),
                jump: Jump::NewFolder,
                badge: "command",
            });
        }
        if move_folder_command(&sw.query) {
            hits.push(Hit {
                title: "Move to folder…".to_string(),
                jump: Jump::MoveToFolder,
                badge: "command",
            });
        }
        if rename_command(&sw.query) {
            hits.push(Hit {
                title: "Rename variable".to_string(),
                jump: Jump::Rename,
                badge: "F2",
            });
        }
        hits.extend(
            find_sheets(&titles, &texts, &sw.query)
                .into_iter()
                .map(|i| Hit {
                    title: titles[i].clone(),
                    badge: if i == self.store.active {
                        "current"
                    } else {
                        ""
                    },
                    jump: Jump::Sheet(i),
                }),
        );
        if !sw.query.trim().is_empty() {
            let titles: Vec<String> = self.trash.iter().map(|t| t.title.clone()).collect();
            let texts: Vec<&str> = self.trash.iter().map(|t| t.text.as_str()).collect();
            for i in find_sheets(&titles, &texts, &sw.query) {
                hits.push(Hit {
                    title: titles[i].clone(),
                    badge: "deleted",
                    jump: Jump::Trash(self.trash[i].id.clone()),
                });
            }
        }
        hits
    }

    fn follow(&mut self, jump: Jump) {
        match jump {
            Jump::Sheet(i) => self.apply(SheetAction::Select(i)),
            Jump::Trash(id) => self.open_preview(id),
            Jump::Settings => self.open_settings(),
            Jump::NewFolder => self.apply(SheetAction::NewFolderAt(None)),
            Jump::MoveToFolder => self.apply(SheetAction::MoveTo(self.store.active)),
            Jump::Rename => {
                self.rename_at = Some(self.store.current().cursor);
                self.focus_editor = false;
                self.popup = None;
            }
        }
    }

    /// The Ctrl+J box: a search field and the matching sheets.
    fn show_switcher(&mut self, ctx: &egui::Context) {
        if self.switcher.is_none() {
            return;
        }
        self.refresh_trash(false);
        let theme = self.theme.clone();
        let hits = self.switcher_hits();
        let mut picked: Option<Jump> = None;
        let mut close = false;

        let frame = design::dialog_pad(&theme, Margin::same(8));
        let width = (ctx.content_rect().width() - 80.0).clamp(280.0, 460.0);
        let modal = egui::Modal::new(egui::Id::unique("omacus-switcher"))
            .frame(frame)
            .backdrop_color(design::backdrop(&theme))
            .area(
                egui::Modal::default_area(egui::Id::unique("omacus-switcher-area"))
                    .anchor(Align2::CENTER_TOP, vec2(0.0, 80.0)),
            )
            .show(ctx, |ui| {
                ui.set_width(width);
                let sw = self.switcher.as_mut().unwrap();
                // Display only. A focused field here would move the IME cursor
                // on every keystroke; the sheet keeps focus and `switcher_keys`
                // applies the characters.
                let mut shown = sw.query.clone();
                let field = ui.add(
                    TextEdit::singleline(&mut shown)
                        .interactive(false)
                        .hint_text("Go to page…")
                        .font(FontId::proportional(15.0))
                        .text_color(theme.foreground)
                        .frame(egui::Frame::NONE.inner_margin(Margin::symmetric(8, 6)))
                        .desired_width(f32::INFINITY),
                );
                if switcher_takes_focus() {
                    field.request_focus();
                }
                let selected = sw.selected;
                ui.add_space(4.0);
                if hits.is_empty() {
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new("  No page matches").color(theme.comment));
                    ui.add_space(4.0);
                }
                for (row, hit) in hits.iter().take(9).enumerate() {
                    let (rect, resp) = ui.allocate_exact_size(
                        vec2(ui.available_width(), theme::token::HIT),
                        Sense::click(),
                    );
                    if row == selected {
                        ui.painter()
                            .rect_filled(rect, design::radius_row(), theme.selection);
                    } else if resp.hovered() {
                        ui.painter()
                            .rect_filled(rect, design::radius_row(), theme.hover);
                    }
                    let color = if row == selected {
                        theme.foreground
                    } else {
                        theme.dim
                    };
                    ui.painter().text(
                        rect.left_center() + vec2(10.0, 0.0),
                        Align2::LEFT_CENTER,
                        &hit.title,
                        FontId::proportional(14.0),
                        color,
                    );
                    if !hit.badge.is_empty() {
                        ui.painter().text(
                            rect.right_center() - vec2(10.0, 0.0),
                            Align2::RIGHT_CENTER,
                            hit.badge,
                            FontId::proportional(12.0),
                            theme.comment,
                        );
                    }
                    if resp.clicked() {
                        picked = Some(hit.jump.clone());
                    }
                }
            });
        if modal.should_close() {
            close = true;
        }
        if let Some(jump) = picked {
            self.switcher = None;
            self.focus_editor = false;
            self.follow(jump);
        } else if close {
            self.switcher = None;
            self.focus_editor = false;
        }
    }

    /// Save, and say so when it fails (once every 30 seconds at most).
    fn save(&mut self) {
        if let Err(e) = self.store.save()
            && self
                .save_error_at
                .is_none_or(|t| t.elapsed() > Duration::from_secs(30))
        {
            self.save_error_at = Some(Instant::now());
            self.toast = Some(Toast::error(format!("Couldn't save {e}")));
        }
        if let Some(title) = self.store.take_conflicts().first() {
            self.toast = Some(Toast::info(format!(
                "\u{201c}{title}\u{201d} changed in another window too; its version is a new page"
            )));
        }
    }

    /// Pick up sheets another Omacus window changed: when this window regains focus,
    /// and every few seconds.
    fn sync_with_other_windows(&mut self, ctx: &egui::Context) {
        const EVERY: Duration = Duration::from_secs(3);
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let regained = focused && !self.focused;
        self.focused = focused;
        if !focused && let Some(copy) = &mut self.copy {
            copy.focused = false;
        }
        if !regained && self.synced_at.elapsed() < EVERY {
            ctx.request_repaint_after(EVERY);
            return;
        }
        self.synced_at = Instant::now();
        let synced = self.store.sync();
        if synced.changed {
            self.side_scroll.synced = true;
            self.hover.invalidate();
        }
        if synced.active_changed {
            self.popup = None;
            self.pending_cursor = Some(self.store.current().cursor);
        }
        if synced.answers_changed {
            self.evaluate();
        }
        ctx.request_repaint_after(EVERY);
    }

    /// A short message at the bottom of the window, fading out; Undo when a sheet
    /// was just deleted.
    fn show_toast(&mut self, ctx: &egui::Context) {
        let Some(toast) = &self.toast else { return };
        let show_for = toast.lasts();
        let age = toast.at.elapsed();
        if age > show_for {
            self.toast = None;
            return;
        }
        let fade = 1.0 - (age.as_secs_f32() / show_for.as_secs_f32()).powi(6);
        let theme = self.theme.clone();
        let (text, undo, sync_move, error, folder) = (
            toast.text.clone(),
            toast.undo,
            toast.sync_move,
            toast.error,
            toast.open_folder.clone(),
        );
        let mut undone = false;
        let mut open_dir = None;
        egui::Area::new(egui::Id::unique("omacus-toast"))
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -24.0))
            .order(Order::Foreground)
            .interactable(undo || folder.is_some())
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(theme.surface().gamma_multiply(fade))
                    .stroke(egui::Stroke::new(1.0, theme.border().gamma_multiply(fade)))
                    .corner_radius(CornerRadius::same(theme::token::RADIUS_LG))
                    .inner_margin(Margin::symmetric(16, 8))
                    .shadow(design::shadow(&theme))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let color = if error {
                                theme.danger()
                            } else {
                                theme.foreground
                            };
                            ui.label(
                                egui::RichText::new(text.as_str())
                                    .size(13.0)
                                    .color(color.gamma_multiply(fade)),
                            );
                            if undo {
                                let button = egui::Button::new(
                                    egui::RichText::new("Undo")
                                        .size(13.0)
                                        .color(theme.accent.gamma_multiply(fade)),
                                )
                                .frame(false);
                                undone = ui.add(button).clicked();
                            }
                            if folder.is_some() {
                                let button = egui::Button::new(
                                    egui::RichText::new("Open folder")
                                        .size(13.0)
                                        .color(theme.accent.gamma_multiply(fade)),
                                )
                                .frame(false);
                                if ui.add(button).clicked() {
                                    open_dir = folder.clone();
                                }
                            }
                        });
                    });
            });
        if let Some(dir) = open_dir
            && let Err(e) = pdf::open_folder(&dir)
        {
            self.toast = Some(Toast::error(e));
        }
        if undone {
            self.toast = None;
            if sync_move {
                if let Some((id, inside)) = self.sync_undo.take() {
                    self.sync.set_in_set(&id, inside);
                    self.sync.ask(sync::Work::SyncNow);
                }
            } else if self.cross_undo.is_some() {
                self.restore_cross_undo();
            } else {
                let before: HashSet<_> = self
                    .store
                    .sheets
                    .iter()
                    .map(|sheet| sheet.id.clone())
                    .collect();
                if self.store.undo_delete().is_some() {
                    for sheet in self
                        .store
                        .sheets
                        .iter()
                        .filter(|sheet| !before.contains(&sheet.id))
                    {
                        self.sync.restore_page(&sheet.id, sheet.stored());
                    }
                    self.sheet_switched();
                    self.touched();
                }
            }
        }
        ctx.request_repaint();
    }

    /// How sync works, then the setup, in this window.
    fn show_sync(&mut self, ctx: &egui::Context) {
        self.tick_sync(ctx);
        if self.help.is_none()
            && !self.sync.frozen()
            && (self.sync.screen != sync::Screen::Closed || self.sync.move_pending().is_some())
        {
            self.help = Some(help::Tab::Sync);
            self.sync_tab_armed = true;
        }
        if let Some(ask) = self.sync.take_announced() {
            let where_name = if ask.inside {
                self.sync.vault_name().to_string()
            } else {
                "On this computer".to_string()
            };
            self.sync_undo = Some((ask.id, !ask.inside));
            self.toast = Some(Toast::moved(format!(
                "Moved {} to {where_name}.",
                ask.title
            )));
        }
    }

    fn tick_sync(&mut self, ctx: &egui::Context) {
        if self.sync.frozen() || self.sync_job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        }
        if self.sync.active() && self.sync.screen == sync::Screen::Closed {
            let pages: HashMap<_, _> = self
                .sync
                .pages()
                .iter()
                .map(|(id, text)| (id, text))
                .collect();
            let edits: Vec<(String, String, bool)> = self
                .store
                .sheets
                .iter()
                .filter_map(|sheet| {
                    let id = &sheet.id;
                    let text = sheet.stored();
                    if pages.get(id).is_some_and(|have| have.as_str() == text) {
                        if self.sync_base.get(id).map(String::as_str) != Some(text) {
                            self.sync_base.insert(id.clone(), text.to_string());
                        }
                        None
                    } else {
                        Some((id.clone(), text.to_string(), sheet.locked()))
                    }
                })
                .collect();
            let mut changed_pages = Vec::new();
            for (id, text, locked) in edits {
                let have = self.sync.page_text(&id).map(str::to_string);
                let base = self.sync_base.get(&id).cloned();
                // A page typed in while the other device's lines arrived has
                // neither copy whole. Both are kept, and the page shows them.
                let shown = match (base, have) {
                    (Some(base), Some(have)) if !locked && base == text => Some(have),
                    (Some(base), Some(_)) if !locked => {
                        let merged = self.sync.note_edit_since(&id, &base, &text);
                        self.sync_poll = Instant::now();
                        merged
                    }
                    _ => {
                        self.sync.note_edit(&id, &text);
                        self.sync_poll = Instant::now();
                        None
                    }
                };
                match shown {
                    Some(shown) => {
                        if !locked && shown != text {
                            if let Some(cursor) = self.store.show_synced(&id, &shown) {
                                self.pending_cursor = Some(cursor);
                            }
                            changed_pages.push(id.clone());
                        }
                        self.sync_base.insert(id, shown);
                    }
                    None => {
                        self.sync_base.insert(id, text);
                    }
                }
            }
            if self.store.affects_answers(&changed_pages) {
                self.evaluate();
            }
        }
        let structural = self.store.structural_state(&self.settings.shared_prefs());
        if structural != self.shared_noted && self.sync.note_structural(&structural) {
            self.store.note_shared(&structural);
            self.shared_noted = structural;
            self.sync_poll = Instant::now();
        } else if structural != self.shared_noted {
            self.shared_noted = structural;
        }
        let waiting = self.sync.waiting() || self.sync.screen == sync::Screen::Waiting;
        if self.sync.remote_ready() {
            self.sync.ack_remote();
            self.sync_poll = Instant::now() - Duration::from_secs(60);
        }
        let mut every = Duration::from_millis(sync::poll_gap_ms(
            waiting,
            self.sync.is_dirty(),
            self.sync.socket_live(),
        ));
        if self.sync.invite_open() {
            every = every.min(Duration::from_millis(sync::INVITE_POLL_MS));
        }
        let screen_waiting = self.sync.screen == sync::Screen::Waiting;
        let screen_closed = self.sync.screen == sync::Screen::Closed;
        if sync::should_poll_sync(self.sync.active(), screen_closed, screen_waiting)
            && self.sync_poll.elapsed() >= every
        {
            self.sync_poll = Instant::now();
            self.sync.ask(sync::Work::Poll);
        }
        if self.sync.screen != sync::Screen::Closed
            || self.sync.chip(Instant::now()).label().is_some()
        {
            ctx.request_repaint_after(every);
        }
    }

    fn reap_sync(&mut self) {
        let Some(rx) = self.sync_job.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(session) => {
                self.sync_job = None;
                self.sync.resume(session);
                if let Some(present) = self.sync.take_present() {
                    self.side_scroll.synced = true;
                    for sheet in &self.store.sheets {
                        if let Some(base) = self.sync_base.get(&sheet.id)
                            && !sheet.locked()
                            && sheet.stored() != base
                            && self
                                .sync
                                .page_text(&sheet.id)
                                .is_some_and(|text| text != sheet.stored())
                        {
                            self.sync.note_edit_since(&sheet.id, base, sheet.stored());
                        }
                    }
                    let bytes = self.sync.library_bytes();
                    self.store.sync();
                    self.store.adopt_library(&bytes);
                    let prefs = self.store.apply_shared(&present);
                    if self.settings.apply_shared_prefs(&prefs) {
                        self.persist_settings();
                        self.theme_from_sync = true;
                    }
                    self.store.remember_library();
                    self.refresh_trash(true);
                    self.shared_noted.clear();
                    self.evaluate();
                } else {
                    let synced = self.store.sync();
                    self.side_scroll.synced |= synced.changed;
                    if synced.answers_changed {
                        self.evaluate();
                    }
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.sync_job = None;
                self.sync.job_lost();
            }
        }
    }

    fn pump_sync(&mut self) {
        if self.sync_job.is_some() || self.sync.frozen() {
            return;
        }
        let work = if self.sync.claim_deferred_load() {
            Some(sync::Work::LoadKey)
        } else if let Some(work) = self.sync.take_pending() {
            Some(work)
        } else if self.sync.claim_retry_save() {
            Some(sync::Work::SaveKey)
        } else {
            None
        };
        let Some(work) = work else {
            return;
        };
        let shell = self.sync.display_shell(&work);
        let mut job = std::mem::replace(&mut self.sync, shell);
        let (tx, rx) = std::sync::mpsc::channel();
        self.sync_job = Some(rx);
        std::thread::spawn(move || {
            job.run_work(work);
            let _ = tx.send(job);
        });
    }

    fn sheet_identity(&self, ui: &egui::Ui, mut space: Rect) {
        use theme::token::*;
        let page = &self.store.sheets[self.store.active];
        let name = page.heading();
        let font = FontId::proportional(TYPE_LABEL);
        if space.width() >= 12.0 * HIT
            && let Some(folder) = self
                .store
                .folder_of(&page.id)
                .and_then(|id| self.store.folder_name(&id))
        {
            let parent = ui.fonts_mut(|fonts| {
                fonts.layout_job(sidebar_label_job(
                    &folder,
                    font.clone(),
                    self.theme.dim,
                    space.width() / 3.0,
                ))
            });
            let x = space.left() + parent.size().x + SPACE_3;
            ui.painter().galley(
                pos2(space.left(), space.center().y - parent.size().y / 2.0),
                parent,
                self.theme.dim,
            );
            ui.painter().text(
                pos2(x, space.center().y),
                Align2::CENTER_CENTER,
                "/",
                font.clone(),
                self.theme.dim,
            );
            space.set_left(x + SPACE_3);
        }
        let title = ui.fonts_mut(|fonts| {
            fonts.layout_job(sidebar_label_job(
                &name,
                font,
                self.theme.foreground,
                space.width(),
            ))
        });
        if title.elided {
            ui.interact(space, ui.scope_id().with("page-name"), Sense::hover())
                .on_hover_text(name);
        }
        ui.painter().galley(
            pos2(space.left(), space.center().y - title.size().y / 2.0),
            title,
            self.theme.foreground,
        );
    }

    fn sync_status(&mut self, ui: &egui::Ui, row: Rect) {
        let theme = &self.theme;
        let chip = self.sync.chip(Instant::now());
        if let Some(label) = chip.label() {
            let ink = if chip == sync::Chip::NotSaved {
                theme.danger()
            } else {
                theme.foreground
            };
            let dot = match chip {
                sync::Chip::NotSaved => theme.danger(),
                sync::Chip::Offline | sync::Chip::Paused => theme.dim,
                _ => theme.defined,
            };
            let galley = ui.painter().layout_no_wrap(
                label.to_string(),
                FontId::proportional(theme::token::TYPE_BODY),
                ink,
            );
            let width = galley.size().x + 28.0;
            let chip = Rect::from_min_size(
                pos2(row.right() - width, row.top()),
                vec2(width, row.height()),
            );
            ui.painter().rect_filled(
                chip,
                CornerRadius::same(theme::token::RADIUS_MD),
                theme.background,
            );
            ui.painter().rect_stroke(
                chip,
                CornerRadius::same(theme::token::RADIUS_MD),
                egui::Stroke::new(1.0, theme.border()),
                egui::StrokeKind::Inside,
            );
            ui.painter()
                .circle_filled(pos2(chip.left() + 12.0, chip.center().y), 4.0, dot);
            ui.painter().galley(
                pos2(chip.left() + 20.0, chip.center().y - galley.size().y / 2.0),
                galley,
                ink,
            );
            let now = Instant::now();
            let hit = ui.interact(chip, ui.scope_id().with("sync-status"), Sense::click());
            let hint = self.sync.chip_hint(now);
            if !hint.is_empty() {
                hit.clone().on_hover_text(hint);
            }
            if hit.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if hit.clicked() {
                if self.sync.status_opens_list(now) {
                    self.sync.show_home();
                } else {
                    self.sync.open_from_status(now);
                }
                self.open_sync_tab();
            }
        }
    }

    /// The update window: what's new, and installing it.
    fn show_update(&mut self, ctx: &egui::Context) {
        if !self.update_open {
            return;
        }
        let Some(latest) = self.updates.available() else {
            self.update_open = false;
            return;
        };
        let theme = self.theme.clone();
        let state = self.updates.state();
        let method = update::method();
        let busy = state == State::Installing;
        let (mut install, mut restart, mut close) = (false, false, false);

        let body = match (&state, method) {
            (State::Installing, _) => "Updating… this takes a few seconds.".to_string(),
            (State::Installed, _) => {
                format!("Updated. Restart Omacus to use {latest}; your pages are saved.")
            }
            (State::Failed(e), _) => format!("The update didn't finish: {e}"),
            (_, Method::Installer | Method::Replace) => format!("You have {}.", update::current()),
            (_, Method::Download) => format!(
                "You have {}. Download the new version from the releases page.",
                update::current()
            ),
        };

        let frame = design::dialog_pad(&theme, Margin::symmetric(24, 20));
        let modal = egui::Modal::new(egui::Id::unique("omacus-update"))
            .frame(frame)
            .backdrop_color(design::backdrop(&theme))
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Omacus").size(20.0).color(theme.accent));
                    ui.label(
                        egui::RichText::new(format!("{latest} is available"))
                            .size(15.0)
                            .color(theme.foreground),
                    );
                });
                ui.add_space(6.0);
                ui.label(egui::RichText::new(body).size(13.5).color(theme.dim));
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    match (&state, method) {
                        (State::Installing, _) => {
                            ui.spinner();
                        }
                        (State::Installed, _) => {
                            restart = design::primary(ui, &theme, "Restart").clicked()
                        }
                        (State::Failed(_), _) | (_, Method::Download) => {
                            if design::primary(ui, &theme, "Download").clicked() {
                                ui.ctx().open_url(egui::OpenUrl::new_tab(format!(
                                    "{}/latest",
                                    update::RELEASES_URL
                                )));
                            }
                        }
                        (_, Method::Installer | Method::Replace) => {
                            install = design::primary(ui, &theme, "Update now").clicked()
                        }
                    }
                    if !busy {
                        if design::quiet(ui, &theme, "What's new").clicked() {
                            ui.ctx()
                                .open_url(egui::OpenUrl::new_tab(update::notes_url(&latest)));
                        }
                        let later = if state == State::Installed {
                            "Later"
                        } else {
                            "Not now"
                        };
                        close = design::quiet(ui, &theme, later).clicked();
                    }
                });
            });
        if modal.should_close() && !busy {
            close = true;
        }

        if install {
            let ctx = ctx.clone();
            self.updates.install(move || ctx.request_repaint());
        }
        if restart {
            self.save();
            match update::relaunch() {
                Ok(()) => ctx.send_viewport_cmd(ViewportCommand::Close),
                Err(e) => eprintln!("omacus: couldn't restart: {e}"),
            }
        }
        if close {
            self.update_open = false;
            self.focus_editor = true;
        }
    }

    fn show_removal(&mut self, ctx: &egui::Context) {
        let count = self.sync.removal_count();
        if count == 0 {
            return;
        }
        let theme = self.theme.clone();
        let body = self.sync.removal_body();
        let titles = self.sync.removal_titles();
        let mut keep = false;
        let mut remove = false;
        let frame = design::dialog_pad(&theme, Margin::symmetric(24, 20));
        let modal = egui::Modal::new(egui::Id::unique("omacus-removal-ask"))
            .frame(frame)
            .backdrop_color(design::backdrop(&theme))
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(
                    egui::RichText::new("Remove these pages?")
                        .size(theme::token::TYPE_TITLE)
                        .color(theme.foreground),
                );
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(body)
                        .size(theme::token::TYPE_BODY)
                        .color(theme.dim),
                );
                if !titles.is_empty() {
                    ui.add_space(8.0);
                    for title in &titles {
                        ui.label(
                            egui::RichText::new(title)
                                .size(theme::token::TYPE_BODY)
                                .color(theme.foreground),
                        );
                    }
                }
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    keep = design::primary(ui, &theme, "Keep them").clicked();
                    remove = design::danger(ui, &theme, "Remove them").clicked();
                });
            });
        if modal.should_close() {
            keep = true;
        }
        if remove {
            self.sync.confirm_removal();
        } else if keep {
            self.sync.decline_removal();
        }
    }

    fn sheet_bar(&mut self, ui: &mut egui::Ui) {
        use theme::token::*;
        let theme = self.theme.clone();
        let i = self.store.active;
        let mut action = None;
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), BAR_ROW), Sense::hover());
        let dots_rect = Rect::from_center_size(
            pos2(row.right() - SCROLLBAR_ROOM - 15.0, row.center().y),
            vec2(30.0, 30.0),
        );
        let dots = ui.interact(dots_rect, ui.scope_id().with("bar-dots"), Sense::click());
        let menu = egui::Popup::menu(&dots).align(egui::RectAlign::BOTTOM_END);
        let lit = dots.hovered() || menu.is_open();
        let painter = ui.painter();
        if lit {
            painter.rect_filled(dots_rect, design::radius_row(), theme.hover);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        painter.rect_stroke(
            dots_rect,
            design::radius_row(),
            egui::Stroke::new(1.0, theme.border()),
            egui::StrokeKind::Inside,
        );
        let color = if lit { theme.foreground } else { theme.dim };
        for dx in [-6.0, 0.0, 6.0] {
            painter.circle_filled(dots_rect.center() + vec2(dx, 0.0), 2.0, color);
        }
        let (first, last) = self.store.at_sibling_edge(i);
        let page_menu = self.page_menu(i);
        let in_set = self
            .store
            .sheets
            .get(i)
            .and_then(|sheet| self.sync.grouped().then(|| self.sync.in_set(&sheet.id)));
        menu.show(|ui| sheet_menu(ui, i, !first, !last, page_menu, in_set, &mut action));
        dots.on_hover_text("Share, copy and more");
        let mut space = row;
        space.set_right(dots_rect.left() - SPACE_2);
        self.sync_status(ui, space);
        space.set_right(space.right() - HIT * 4.0 - SPACE_2);
        ui.painter().hline(
            row.expand(SPACE_5).x_range(),
            row.bottom() + SPACE_2,
            egui::Stroke::new(1.0, theme.border()),
        );
        ui.add_space(SPACE_4);

        if let Some(a) = action {
            self.apply(a);
            if self.lock_ask.is_none() {
                self.focus_editor = !self.page_find.focus;
            }
        }
        if !self.page_find.open || space.width() < HIT * 13.0 {
            self.sheet_identity(ui, space);
        }
        if self.page_find.open {
            let sheet = &self.store.sheets[self.store.active];
            show_page_find(
                ui,
                &self.theme,
                &mut self.page_find,
                &sheet.id,
                &sheet.text,
                space,
            );
            if !self.page_find.open {
                self.focus_editor = true;
            }
        }
    }

    /// One labeled Settings row. Help, sync, About, and updates live in that window.
    fn sidebar_footer(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
        let response = ui.interact(row, ui.scope_id().with("settings-footer"), Sense::click());
        if response.hovered() {
            ui.painter()
                .rect_filled(row, design::radius_row(), theme.hover);
        }
        paint_icon(
            ui.painter(),
            Icon::Gear,
            pos2(row.left() + 18.0, row.center().y),
            theme.dim,
        );
        ui.painter().text(
            pos2(row.left() + 36.0, row.center().y),
            Align2::LEFT_CENTER,
            "Settings",
            FontId::proportional(theme::token::TYPE_BODY),
            theme.dim,
        );
        if self.updates.available().is_some() {
            ui.painter()
                .circle_filled(pos2(row.right() - 12.0, row.center().y), 3.0, theme.accent);
        }
        if response
            .on_hover_text("Settings, sync, help and About")
            .clicked()
        {
            self.open_settings();
        }
    }

    fn narrow(&self, ctx: &egui::Context) -> bool {
        ctx.content_rect().width() < self.store.sidebar_width + MIN_NOTE
    }

    fn toggle_sidebar(&mut self, ctx: &egui::Context) {
        if self.narrow(ctx) {
            self.side_drawer = !self.side_drawer;
            if self.side_drawer {
                self.popup = None;
                self.focus_editor = false;
                if let Some(id) = self.editor_id {
                    ctx.memory_mut(|m| m.surrender_focus(id));
                }
                return;
            }
        } else {
            self.store.toggle_sidebar();
            self.touched();
        }
        self.focus_editor = !self.page_find.open;
        if self.focus_editor
            && let Some(id) = self.editor_id
        {
            ctx.memory_mut(|memory| {
                if !memory.has_focus(id) {
                    memory.request_focus(id);
                }
            });
        }
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let theme = self.theme.clone();
        let mut action = None;
        let mut preview = None;
        let mut restore = None;
        let mut purge = None;
        self.refresh_trash(false);

        ui.spacing_mut().item_spacing.y = 0.0;
        let grouped = self.sync.grouped();
        if !grouped {
            self.side_scope = SidePass::All;
        }
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), BAR_ROW), Sense::hover());
        let id = ui.scope_id();
        let collapse = icon_button(
            ui,
            icon_slot(row, 0),
            id.with("collapse-side"),
            &theme,
            Icon::Sidebar,
        );
        if collapse
            .on_hover_text("Collapse sidebar (Ctrl+B)")
            .clicked()
        {
            self.toggle_sidebar(ui.ctx());
        }
        let picker_rect =
            Rect::from_min_max(row.min, pos2(icon_slot(row, 0).left() - 4.0, row.bottom()));
        let picker = ui.interact(picker_rect, id.with("vault-switch"), Sense::click());
        let label = match (grouped, self.side_scope) {
            (false, _) | (_, SidePass::Here) => "On this device",
            (_, SidePass::Vault) => self.sync.vault_name(),
            (_, SidePass::All) => "All pages",
        };
        let galley = ui.ctx().fonts_mut(|f| {
            f.layout_job(sidebar_label_job(
                label,
                FontId::proportional(theme::token::TYPE_LABEL),
                theme.foreground,
                (picker_rect.width() - 32.0).max(20.0),
            ))
        });
        if picker.hovered() {
            ui.painter()
                .rect_filled(picker_rect, design::radius_row(), theme.hover);
        }
        ui.painter().galley(
            pos2(row.left() + 8.0, row.center().y - galley.size().y / 2.0),
            galley,
            theme.foreground,
        );
        paint_chevron(
            ui.painter(),
            pos2(picker_rect.right() - 10.0, row.center().y),
            false,
            theme.dim,
        );
        egui::Popup::menu(&picker).show(|ui| {
            ui.spacing_mut().interact_size.y = theme::token::HIT;
            ui.set_min_width(220.0);
            if grouped {
                for (scope, label) in [
                    (SidePass::All, "All pages".to_string()),
                    (SidePass::Vault, self.sync.vault_name().to_string()),
                    (SidePass::Here, "On this device".to_string()),
                ] {
                    let detail = match scope {
                        SidePass::All => "Across your vaults",
                        SidePass::Vault => "Synced across devices",
                        SidePass::Here => "Local only",
                    };
                    if vault_choice(ui, &theme, &label, detail, self.side_scope == scope).clicked()
                    {
                        self.side_scope = scope;
                        self.side_query.clear();
                        self.side_trash_open = false;
                    }
                }
                ui.separator();
            } else {
                vault_choice(ui, &theme, "On this device", "Local only", true);
                ui.separator();
            }
            if self.sync.entry_visible()
                && ui
                    .button(if self.sync.paused() {
                        "Sync paused…"
                    } else if grouped {
                        "Vault sync settings"
                    } else {
                        "Turn on sync…"
                    })
                    .clicked()
            {
                self.open_sync_tab();
            }
        });
        ui.add_space(theme::token::SPACE_3);
        let (tools_row, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), theme::token::HIT),
            Sense::hover(),
        );
        let plus = icon_button(
            ui,
            icon_slot(tools_row, 0),
            id.with("new-sheet"),
            &theme,
            Icon::Plus,
        );
        let search_rect = Rect::from_min_max(
            tools_row.min,
            pos2(icon_slot(tools_row, 0).left() - 8.0, tools_row.bottom()),
        );
        egui::Popup::menu(&plus).show(|ui| {
            if grouped && self.side_scope == SidePass::All {
                ui.label("Create a page in");
                for (scope, label) in [
                    (SidePass::Vault, self.sync.vault_name().to_string()),
                    (SidePass::Here, "On this device".to_string()),
                ] {
                    if ui.button(label).clicked() {
                        self.side_scope = scope;
                        action = Some(SheetAction::New);
                    }
                }
            } else if ui.button("New page").clicked() {
                action = Some(SheetAction::New);
            }
            if (!grouped || self.side_scope != SidePass::Here) && ui.button("New folder").clicked()
            {
                if grouped {
                    self.side_scope = SidePass::Vault;
                }
                action = Some(SheetAction::NewFolderAt(None));
            }
        });
        plus.on_hover_text("Create a page or folder");
        {
            let rect = search_rect;
            ui.painter()
                .rect_filled(rect, design::radius_row(), theme.background);
            let input = Rect::from_min_max(pos2(rect.left() + 28.0, rect.top()), rect.max);
            let response = ui.put(
                input,
                egui::TextEdit::singleline(&mut self.side_query)
                    .id(egui::Id::unique("side-page-search"))
                    .hint_text("Find a page…")
                    .font(FontId::proportional(theme::token::TYPE_BODY))
                    .frame(Frame::NONE)
                    .margin(Margin {
                        left: 4,
                        right: 8,
                        top: 0,
                        bottom: 0,
                    })
                    .align(Align2::LEFT_CENTER)
                    .min_size(input.size())
                    .desired_width(input.width()),
            );
            paint_icon(
                ui.painter(),
                Icon::Search,
                pos2(rect.left() + 16.0, rect.center().y),
                theme.text_secondary(),
            );
            ui.painter().rect_stroke(
                rect,
                design::radius_row(),
                egui::Stroke::new(
                    if response.has_focus() { 1.5 } else { 1.0 },
                    if response.has_focus() {
                        theme.accent
                    } else {
                        theme.border()
                    },
                ),
                egui::StrokeKind::Inside,
            );
            if response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.side_query.clear();
            }
        }
        ui.add_space(theme::token::SPACE_3);

        let entries = if self.side_query.trim().is_empty() {
            self.store.side_entries()
        } else {
            self.store
                .sheets
                .iter()
                .map(|sheet| crate::sheets::SideEntry {
                    kind: SideKind::Page {
                        id: sheet.id.clone(),
                    },
                    depth: 0,
                })
                .collect()
        };
        let headings: HashMap<String, String> = self
            .store
            .sheets
            .iter()
            .map(|s| (s.id.clone(), s.heading()))
            .collect();
        let indexes: HashMap<String, usize> = self
            .store
            .sheets
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id.clone(), i))
            .collect();
        let viewing = self.preview.clone();
        let mut dropped: Option<(String, Place)> = None;
        let mut expand_id: Option<String> = None;
        let vault_rows = vault_row_indexes(
            &entries,
            |id| self.sync.in_set(id),
            |folder| self.store.pages_in_folder(folder),
        );
        let passes = if grouped && self.side_scope == SidePass::All {
            vec![SidePass::Vault, SidePass::Here]
        } else if grouped {
            vec![self.side_scope]
        } else {
            vec![SidePass::All]
        };
        let query = self.side_query.trim().to_lowercase();
        let list_id = id.with(("sidebar-rows", self.side_scope, &query));
        let mut sections = Vec::new();
        for pass in passes {
            let mut rows = Vec::new();
            for (index, entry) in entries.iter().enumerate() {
                if !pass.includes(grouped, vault_rows.contains(&index)) {
                    continue;
                }
                let (row_id, label) = match &entry.kind {
                    SideKind::Page { id } => {
                        let Some(heading) = headings.get(id) else {
                            continue;
                        };
                        (list_id.with((pass, "page", id)), heading)
                    }
                    SideKind::Folder { id, name, .. } if pass != SidePass::Here => {
                        (list_id.with((pass, "folder", id)), name)
                    }
                    SideKind::Folder { .. } => continue,
                };
                if query.is_empty() || label.to_lowercase().contains(&query) {
                    rows.push((row_id, entry));
                }
            }
            sections.push((pass, rows));
        }
        let mut area = egui::ScrollArea::vertical();
        let row_ids = sections
            .iter()
            .flat_map(|(_, rows)| rows.iter().map(|(id, _)| *id));
        if let Some(offset) = self.side_scroll.take_adjustment(row_ids) {
            area = area.vertical_scroll_offset(offset);
        }
        let mut position = 0;
        let output = area
            .auto_shrink([false, false])
            .min_scrolled_height(SIDEBAR_ROW)
            .max_height((ui.available_height() - 38.0 - theme::token::HIT - 8.0).max(0.0))
            .show(ui, |ui| {
                for (pass, rows) in sections {
                    if grouped && self.side_scope == SidePass::All {
                        if pass == SidePass::Here {
                            ui.add_space(10.0);
                        }
                        let label = match pass {
                            SidePass::Vault => self.sync.vault_name().to_string(),
                            SidePass::Here => "On this device".to_string(),
                            SidePass::All => String::new(),
                        };
                        section_label(ui, &theme, &label);
                        ui.add_space(4.0);
                    }
                    let shown = rows.len();
                    for (row_id, entry) in rows {
                        let top = ui.next_widget_position().y;
                        if top < ui.clip_rect().bottom() && top + SIDEBAR_ROW > ui.clip_rect().top()
                        {
                            self.side_scroll.visible.insert(row_id, position);
                        }
                        position += 1;
                        let indent = if pass == SidePass::Here {
                            0.0
                        } else {
                            entry.depth as f32 * theme::token::SPACE_4
                        };
                        match &entry.kind {
                            SideKind::Folder {
                                id: folder_id,
                                name,
                                collapsed,
                            } => {
                                let resp = sidebar_row(
                                    ui,
                                    &theme,
                                    RowLook {
                                        id: row_id,
                                        heading: name,
                                        selected: false,
                                        accent: false,
                                        indent,
                                        chevron: Some(*collapsed),
                                        drag: true,
                                        lock: self.store.folder_lock(folder_id),
                                        bright: true,
                                    },
                                );
                                resp.dnd_set_drag_payload(DragPayload {
                                    id: folder_id.clone(),
                                    folder: true,
                                });
                                let dots = sidebar_dots(
                                    ui,
                                    &resp.rect,
                                    ui.scope_id().with(("folder-dots", folder_id.clone())),
                                );
                                let menu = egui::Popup::menu(&dots);
                                let open = menu.is_open();
                                if resp.hovered() || dots.hovered() || open {
                                    dots_button(ui, &dots, &theme, open);
                                }
                                let can_nest = self.store.can_nest_folder(Some(folder_id));
                                let flock = self.store.folder_lock(folder_id);
                                let any_open = self.store.any_unlocked();
                                let folder_id = folder_id.clone();
                                menu.show(|ui| {
                                    folder_menu(
                                        ui,
                                        &folder_id,
                                        can_nest,
                                        flock,
                                        any_open,
                                        &mut action,
                                    );
                                });
                                let pick = resp.clicked() && !dots.clicked();
                                dots.on_hover_text("Rename, or delete the folder");
                                resp.context_menu(|ui| {
                                    folder_menu(
                                        ui,
                                        &folder_id,
                                        can_nest,
                                        flock,
                                        any_open,
                                        &mut action,
                                    );
                                });
                                if pick {
                                    action = Some(SheetAction::ToggleFolder(folder_id.clone()));
                                }
                                self.note_drop(
                                    ui,
                                    &resp,
                                    &folder_id,
                                    DropTarget {
                                        folder: true,
                                        collapsed: *collapsed,
                                        dropped: &mut dropped,
                                        expand_id: &mut expand_id,
                                    },
                                );
                            }
                            SideKind::Page { id } => {
                                let Some(&i) = indexes.get(id) else {
                                    continue;
                                };
                                let heading =
                                    headings.get(id).map(String::as_str).unwrap_or("Untitled");
                                let active = i == self.store.active && viewing.is_none();
                                let (first, last) = self.store.at_sibling_edge(i);
                                let page_menu = self.page_menu(i);
                                let in_set = grouped.then_some(pass == SidePass::Vault);
                                let resp = sidebar_row(
                                    ui,
                                    &theme,
                                    RowLook {
                                        id: row_id,
                                        heading,
                                        selected: active,
                                        accent: true,
                                        indent,
                                        chevron: None,
                                        drag: true,
                                        lock: self.store.page_lock(id),
                                        bright: false,
                                    },
                                );
                                resp.dnd_set_drag_payload(DragPayload {
                                    id: id.clone(),
                                    folder: false,
                                });
                                let dots = sidebar_dots(
                                    ui,
                                    &resp.rect,
                                    ui.scope_id().with(("sheet-dots", id)),
                                );
                                let menu = egui::Popup::menu(&dots);
                                let open = menu.is_open();
                                if active || resp.hovered() || dots.hovered() || open {
                                    dots_button(ui, &dots, &theme, open);
                                }
                                menu.show(|ui| {
                                    sheet_menu(ui, i, !first, !last, page_menu, in_set, &mut action)
                                });
                                let pick = resp.clicked() && !dots.clicked();
                                dots.on_hover_text("Share, copy and more");
                                if pick {
                                    action = Some(SheetAction::Select(i));
                                }
                                resp.context_menu(|ui| {
                                    sheet_menu(
                                        ui,
                                        i,
                                        !first,
                                        !last,
                                        page_menu,
                                        in_set,
                                        &mut action,
                                    );
                                });
                                self.note_drop(
                                    ui,
                                    &resp,
                                    id,
                                    DropTarget {
                                        folder: false,
                                        collapsed: false,
                                        dropped: &mut dropped,
                                        expand_id: &mut expand_id,
                                    },
                                );
                            }
                        }
                    }
                    if grouped && pass == SidePass::Here && shown == 0 {
                        // Wrapped to the sidebar. On one line it ran off the edge
                        // at the usual width and read "stay o".
                        let galley = ui.painter().layout(
                            "Pages you move here stay on this computer.".to_string(),
                            FontId::proportional(theme::token::TYPE_CAPTION),
                            theme.text_muted(),
                            (ui.available_width() - 28.0).max(40.0),
                        );
                        let (hint, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), galley.size().y + 12.0),
                            Sense::hover(),
                        );
                        ui.painter().galley(
                            pos2(hint.left() + 14.0, hint.top() + 6.0),
                            galley,
                            theme.text_muted(),
                        );
                    }
                }
                if grouped && self.sync.waiting() {
                    let resp = sidebar_row(
                        ui,
                        &theme,
                        RowLook {
                            id: ui.scope_id().with("device-waiting"),
                            heading: "Device waiting",
                            selected: false,
                            accent: false,
                            indent: 0.0,
                            chevron: None,
                            drag: false,
                            lock: None,
                            bright: true,
                        },
                    );
                    if resp
                        .on_hover_text("Approve this phone or computer")
                        .clicked()
                    {
                        self.sync.open_approve();
                    }
                }
                if self.side_trash_open && !self.trash.is_empty() {
                    ui.add_space(14.0);
                    section_label(ui, &theme, "Recently deleted");
                    if design::quiet(ui, &theme, "Empty Recently deleted…").clicked() {
                        let ids = self
                            .trash
                            .iter()
                            .filter(|item| {
                                self.side_scope
                                    .includes(grouped, self.sync.in_set(&item.id))
                            })
                            .map(|item| item.id.clone())
                            .collect();
                        purge = Some(TrashPurge::All(ids));
                    }
                    ui.add_space(4.0);
                    let trash = self.trash.clone();
                    for item in trash {
                        if !self
                            .side_scope
                            .includes(grouped, self.sync.in_set(&item.id))
                        {
                            continue;
                        }
                        let heading = if item.locked {
                            crate::sheets::LOCKED_TITLE.to_string()
                        } else {
                            heading_of(&item.text)
                        };
                        let selected = viewing.as_deref() == Some(item.id.as_str());
                        let resp = sidebar_row(
                            ui,
                            &theme,
                            RowLook {
                                id: ui.scope_id().with(("trash-row", &item.id)),
                                heading: &heading,
                                selected,
                                accent: false,
                                indent: 0.0,
                                chevron: None,
                                drag: false,
                                lock: item.locked.then_some(true),
                                bright: false,
                            },
                        );
                        let dots = sidebar_dots(
                            ui,
                            &resp.rect,
                            ui.scope_id().with(("trash-dots", item.id.clone())),
                        );
                        let menu = egui::Popup::menu(&dots);
                        let open = menu.is_open();
                        let mut choice = None;
                        if selected || resp.hovered() || dots.hovered() || open {
                            dots_button(ui, &dots, &theme, open);
                        }
                        menu.show(|ui| trash_menu(ui, &mut choice));
                        let pick = resp.clicked() && !dots.clicked();
                        dots.on_hover_text("Restore or delete forever");
                        resp.context_menu(|ui| trash_menu(ui, &mut choice));
                        if pick {
                            preview = Some(item.id.clone());
                        }
                        match choice {
                            Some(TrashChoice::Restore) => restore = Some(item.id),
                            Some(TrashChoice::Forever) => purge = Some(TrashPurge::Page(item.id)),
                            None => {}
                        }
                    }
                }
                let (rest, filler) = ui.allocate_exact_size(
                    vec2(ui.available_width(), ui.available_height().max(28.0)),
                    Sense::click(),
                );
                filler.context_menu(|ui| {
                    if ui.button("New page").clicked() {
                        action = Some(SheetAction::New);
                    }
                    if ui.button("New folder").clicked() {
                        action = Some(SheetAction::NewFolderAt(None));
                    }
                });
                if let Some(payload) = filler.dnd_hover_payload::<DragPayload>() {
                    paint_drop_line(ui.painter(), rest, true, theme.accent);
                    let _ = payload;
                }
                if let Some(payload) = filler.dnd_release_payload::<DragPayload>() {
                    dropped = Some((payload.id.clone(), Place::RootEnd));
                }
            });

        self.side_scroll.offset = output.state.unclamped_offset().y;
        if let Some(id) = expand_id {
            let due = match &self.drag_expand {
                Some((hover, at)) if hover == &id => at.elapsed() >= Duration::from_millis(450),
                _ => {
                    self.drag_expand = Some((id, Instant::now()));
                    false
                }
            };
            if due {
                let id = self.drag_expand.take().map(|(id, _)| id);
                if let Some(id) = id {
                    self.store.expand_folder(&id);
                    self.touched();
                }
            }
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        } else {
            self.drag_expand = None;
        }
        if egui::DragAndDrop::payload::<DragPayload>(ui.ctx()).is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
            self.paint_drag_chip(ui.ctx());
        }
        if let Some((id, spot)) = dropped {
            let folder = self.store.folder_name(&id).is_some();
            let target = match &spot {
                Place::Before(target) | Place::After(target) | Place::Into(target) => {
                    Some(target.clone())
                }
                Place::RootEnd => None,
            };
            let ask = if self.sync.grouped() && !folder {
                target.and_then(|target| {
                    if self.store.folder_name(&target).is_some() {
                        return None;
                    }
                    if self.sync.in_set(&id) == self.sync.in_set(&target) {
                        return None;
                    }
                    let title = self
                        .store
                        .sheets
                        .iter()
                        .find(|sheet| sheet.id == id)
                        .map(|sheet| sheet.heading())
                        .unwrap_or_default();
                    Some((title, self.sync.in_set(&target)))
                })
            } else {
                None
            };
            if let Some((title, inside)) = ask {
                self.sync.ask_set_move(&id, &title, inside);
            } else {
                self.place_page(&id, spot);
            }
        }

        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.next_widget_position().y,
            egui::Stroke::new(1.0, theme.border()),
        );
        ui.add_space(theme::token::SPACE_1);
        let count = self
            .trash
            .iter()
            .filter(|item| {
                self.side_scope
                    .includes(grouped, self.sync.in_set(&item.id))
            })
            .count();
        let (trash_row, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
        let trash_button = ui.interact(
            trash_row,
            ui.scope_id().with("recently-deleted"),
            Sense::click(),
        );
        if trash_button.hovered() {
            ui.painter()
                .rect_filled(trash_row, design::radius_row(), theme.hover);
        }
        paint_chevron(
            ui.painter(),
            pos2(trash_row.left() + 18.0, trash_row.center().y),
            !self.side_trash_open,
            theme.dim,
        );
        let label = if count > 0 {
            format!("Recently deleted · {count}")
        } else {
            "Recently deleted".to_string()
        };
        ui.painter().text(
            pos2(trash_row.left() + 36.0, trash_row.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(theme::token::TYPE_BODY),
            theme.dim,
        );
        if trash_button.clicked() {
            self.side_trash_open = !self.side_trash_open;
        }
        self.sidebar_footer(ui, &theme);

        if let Some(a) = action {
            if matches!(a, SheetAction::Select(_) | SheetAction::New) {
                self.side_drawer = false;
            }
            self.apply(a);
        }
        if let Some(id) = preview {
            self.side_drawer = false;
            self.open_preview(id);
        }
        if let Some(id) = restore {
            self.restore_trashed(&id);
        }
        if let Some(target) = purge {
            self.trash_purge = Some(target);
        }
    }

    /// A drag hovering `resp`. Paints the drop line or the folder highlight, and
    /// remembers a collapsed folder so it can open after a short hover.
    fn note_drop(&self, ui: &egui::Ui, resp: &egui::Response, id: &str, target: DropTarget) {
        let Some(payload) = resp.dnd_hover_payload::<DragPayload>() else {
            return;
        };
        if payload.id == id {
            return;
        }
        let DropTarget {
            folder,
            collapsed,
            dropped,
            expand_id,
        } = target;
        let Some(pos) = ui.input(|i| i.pointer.interact_pos()) else {
            return;
        };
        let rect = resp.rect;
        let rel = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let into = folder && (0.28..0.72).contains(&rel);
        let spot = if into {
            if collapsed {
                *expand_id = Some(id.to_string());
            }
            ui.painter().rect_stroke(
                rect,
                design::radius_row(),
                egui::Stroke::new(1.5, self.theme.accent),
                egui::StrokeKind::Inside,
            );
            Place::Into(id.to_string())
        } else if rel < 0.5 {
            paint_drop_line(ui.painter(), rect, true, self.theme.accent);
            Place::Before(id.to_string())
        } else {
            paint_drop_line(ui.painter(), rect, false, self.theme.accent);
            Place::After(id.to_string())
        };
        if resp.dnd_release_payload::<DragPayload>().is_some() {
            *dropped = Some((payload.id.clone(), spot));
        }
    }

    fn paint_drag_chip(&self, ctx: &egui::Context) {
        let Some(payload) = egui::DragAndDrop::payload::<DragPayload>(ctx) else {
            return;
        };
        let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) else {
            return;
        };
        let label = if payload.folder {
            self.store
                .folder_name(&payload.id)
                .unwrap_or_else(|| "Folder".into())
        } else {
            self.store
                .sheets
                .iter()
                .find(|s| s.id == payload.id)
                .map(|s| s.heading())
                .unwrap_or_else(|| "Page".into())
        };
        let theme = &self.theme;
        let galley = ctx.fonts_mut(|f| {
            f.layout_job(sidebar_label_job(
                &label,
                FontId::proportional(13.0),
                theme.foreground,
                180.0,
            ))
        });
        let size = galley.size() + vec2(16.0, 8.0);
        let rect = Rect::from_min_size(pos + vec2(12.0, 12.0), size);
        let painter = ctx.layer_painter(egui::LayerId::new(
            Order::Tooltip,
            egui::Id::unique("omacus-drag"),
        ));
        painter.rect_filled(
            rect,
            CornerRadius::same(theme::token::RADIUS_SM),
            theme.sidebar,
        );
        painter.rect_stroke(
            rect,
            CornerRadius::same(theme::token::RADIUS_SM),
            egui::Stroke::new(1.0, theme.accent),
            egui::StrokeKind::Inside,
        );
        painter.galley(rect.min + vec2(8.0, 4.0), galley, theme.foreground);
    }

    fn scroll_sheet(&mut self, ui: &mut egui::Ui) {
        let page = &self.store.sheets[self.store.active];
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("scroll", &page.id))
            .animated(false)
            .auto_shrink([false, false]);
        if page.cursor != 0 && !self.restored.contains(&page.id) {
            let mut job = highlight::layout(
                &page.text,
                &self.vars,
                &self.theme,
                FontId::monospace(FONT_SIZE),
            );
            job.wrap.max_width = editor_width(ui, self.settings.hide_answers);
            let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
            let row = galley.pos_from_cursor(CCursor::new(page.cursor));
            let bottom = (row.bottom() + ui.spacing().item_spacing.y).min(galley.size().y);
            area = area.vertical_scroll_offset((bottom - ui.available_height()).max(0.0));
            self.highlighted = Some(Arc::clone(&galley.job));
        }
        area.show(ui, |ui| self.sheet(ui));
    }

    fn sheet(&mut self, ui: &mut egui::Ui) {
        let theme = self.theme.clone();
        let font = FontId::monospace(FONT_SIZE);
        let inline = self.settings.hide_answers;
        let editor_width = editor_width(ui, inline);
        let idle = self.edited_at.elapsed();
        let cursor_line = self.cursor_line;
        if let Some(remaining) = HINT_IDLE.checked_sub(idle)
            && cursor_line
                .and_then(|line| self.results.get(line))
                .is_some_and(|r| r.hint)
        {
            ui.ctx().request_repaint_after(remaining);
        }
        let (min_rows, answers) = ui.ctx().fonts_mut(|f| {
            let answers: Vec<_> = self
                .results
                .iter()
                .enumerate()
                .map(|(line, r)| {
                    if r.hint && !r.stale && r.note.is_some() {
                        let editing = cursor_line == Some(line);
                        return name_hint_visible(editing, idle).then_some(Answer::Hint);
                    }
                    let text = match (&r.kind, r.note.as_deref()) {
                        (Kind::Value, _) if !r.display.is_empty() => r.display.clone(),
                        (Kind::Error, Some(note)) if !r.stale && !r.hint => note.to_string(),
                        _ => return None,
                    };
                    let swatch = if r.color.is_some() {
                        swatch_room(&font)
                    } else {
                        0.0
                    };
                    let mut job = egui::text::LayoutJob::simple(
                        text,
                        font.clone(),
                        Color32::PLACEHOLDER,
                        editor_width - swatch,
                    );
                    job.wrap.break_anywhere = job.text.starts_with('-');
                    let galley = f.layout_job(job);
                    Some(Answer::Text { galley, swatch })
                })
                .collect();
            let rows = (ui.available_height() / f.row_height(&font))
                .floor()
                .max(1.0);
            (rows as usize, answers)
        });

        let row_height = font.size + theme::token::SPACE_2;

        let page = self.store.current();
        let editor_id = sheet_editor_id(&page.id);
        let restore = self.restored.insert(page.id.clone());
        if restore {
            let mut state = TextEdit::load_state(ui.ctx(), editor_id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(page.cursor))));
            state.store(ui.ctx(), editor_id);
        }

        // A name field is a real text editor. The page must not keep the keys.
        if self.naming() {
            self.focus_editor = false;
            if let Some(id) = self.editor_id {
                ui.ctx().memory_mut(|mem| mem.surrender_focus(id));
            }
        }

        // One editor per sheet, so each keeps its own cursor and undo history.
        let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _: f32| {
            let mut job = self
                .highlighted
                .as_deref()
                .filter(|job| job.text == buf.as_str())
                .cloned()
                .unwrap_or_else(|| {
                    highlight::layout(buf.as_str(), &self.vars, &theme, font.clone())
                });
            job.wrap.max_width = editor_width;
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            self.highlighted = Some(Arc::clone(&galley.job));
            make_room_for_answers(galley, &answers, editor_width, row_height)
        };
        let before_edit = self.store.sheets[self.store.active].text.clone();
        let highlights = self
            .page_find
            .open
            .then(|| ui.painter().add(egui::Shape::Noop));
        let output = TextEdit::multiline(&mut self.store.sheets[self.store.active].text)
            .id(editor_id)
            .font(font.clone())
            .frame(Frame::NONE)
            .desired_width(ui.available_width() - SCROLLBAR_ROOM)
            .desired_rows(min_rows)
            .event_filter(sheet_event_filter(self.switcher.is_some()))
            .layouter(&mut layouter)
            .show(ui);
        let response = &output.response.response;

        self.editor_id = Some(response.id);
        if self.demo_rename {
            self.demo_rename = false;
            let text = self.store.current().text.clone();
            if let Some((at, _)) = text.match_indices("rent").nth(1) {
                self.open_rename(at);
                if let Some(session) = &mut self.rename {
                    session.buffer = "fee".into();
                }
            }
        } else if let Some(at) = self.rename_at.take() {
            self.open_rename(at);
            if self.rename.is_none() {
                self.focus_editor = true;
                self.toast = Some(Toast::info("Put the cursor on a variable name."));
            }
        }
        let viewport = vec2(editor_width, ui.clip_rect().height());
        let resized = self
            .visible_caret
            .is_some_and(|(id, size)| id == response.id && size != viewport);
        let follow = (self.reveal_while_calculating.take() == Some(response.id) || resized)
            && self.pending_cursor.is_none()
            && !ui.input(|i| {
                i.pointer.any_pressed()
                    || i.pointer.any_down()
                    || i.smooth_scroll_delta() != Vec2::ZERO
            });
        let match_start = |index: usize| CCursor {
            prefer_next_row: true,
            ..CCursor::new(index)
        };
        let mut reveal = None;
        if let Some(range) = self.page_find.selection.take() {
            self.pending_cursor = None;
            let mut state = output.state.clone();
            state.cursor.set_char_range(Some(CCursorRange::two(
                CCursor::new(range.start),
                CCursor::new(range.end),
            )));
            state.store(ui.ctx(), response.id);
            reveal = Some((match_start(range.start), None));
            ui.ctx().request_repaint();
        } else if restore || self.pending_cursor.is_some() {
            let mut cursor = output.state.cursor.char_range().map(|range| range.primary);
            if let Some(pos) = self.pending_cursor.take() {
                cursor = Some(CCursor::new(pos));
                let mut state = output.state.clone();
                state
                    .cursor
                    .set_char_range(Some(CCursorRange::one(CCursor::new(pos))));
                state.store(ui.ctx(), response.id);
            }
            if restore {
                reveal = cursor.map(|cursor| (cursor, None));
            }
            ui.ctx().request_repaint();
        }
        if self.switcher.is_some() {
            self.focus_editor = false;
        } else if std::mem::take(&mut self.focus_editor) && !response.has_focus() {
            response.request_focus();
        }

        if let Some(layer) = highlights {
            if response.changed() {
                self.page_find.refresh(&self.store.current().text);
            }
            let offset = output.galley_pos.to_vec2();
            let mut shapes = Vec::new();
            crate::page_find::visible_matches(
                &output.galley,
                ui.clip_rect().translate(-offset),
                &self.page_find.ranges,
                |index, rect| {
                    let rect = rect.translate(offset);
                    let current = index == self.page_find.index;
                    let fill = if current {
                        theme.selection
                    } else {
                        theme.accent.linear_multiply(0.12)
                    };
                    shapes.push(egui::Shape::rect_filled(rect, 0.0, fill));
                    if current {
                        shapes.push(egui::Shape::line_segment(
                            [rect.left_bottom(), rect.right_bottom()],
                            egui::Stroke::new(1.5, theme.accent),
                        ));
                    }
                },
            );
            ui.painter().set(layer, egui::Shape::Vec(shapes));
            let jump = std::mem::take(&mut self.page_find.reveal);
            if (jump || follow)
                && let Some(range) = self.page_find.ranges.get(self.page_find.index)
            {
                reveal = Some((
                    match_start(range.start),
                    jump.then_some(egui::Align::Center),
                ));
            }
        } else if follow && let Some(range) = output.state.cursor.char_range() {
            reveal.get_or_insert((range.primary, None));
        }
        if let Some((cursor, align)) = reveal {
            if !self.results_exact {
                self.reveal_while_calculating = Some(response.id);
            }
            let rect = output
                .galley
                .pos_from_cursor(cursor)
                .translate(output.galley_pos.to_vec2());
            ui.scroll_to_rect(rect, align);
            if !ui.clip_rect().contains_rect(rect) {
                ui.request_discard("Show the requested editor row on the first paint");
            }
        }

        let changed = response.changed();
        self.visible_caret = output.state.cursor.char_range().and_then(|range| {
            let rect = output
                .galley
                .pos_from_cursor(range.primary)
                .translate(output.galley_pos.to_vec2());
            ui.clip_rect()
                .intersects(rect)
                .then_some((response.id, viewport))
        });
        if changed {
            self.store.current().mark_dirty();
            self.edited_at = Instant::now();
            self.evaluate_edit();
            self.reveal_while_calculating = Some(response.id);
            self.touched();
            let after_edit = self.store.current().text.clone();
            self.note_definition_edit(&before_edit, &after_edit);
            self.note_cross_undo();
        }

        let cursor = output
            .cursor_range
            .filter(|r| r.primary == r.secondary)
            .map(|r| r.primary.index.0);
        if let Some(c) = output.cursor_range.map(|r| r.primary.index.0) {
            self.cursor_line = Some(line_at(&self.store.current().text, c));
            self.store.set_cursor(c);
            if self.store.has_unsaved() {
                self.touched();
            }
        }

        // Suggest while typing; any other cursor movement closes the popup.
        // A popup opened with Ctrl+Space keeps Enter-to-accept while the word grows.
        match cursor {
            Some(c) if changed && response.has_focus() => {
                let explicit = self.popup.as_ref().is_some_and(|p| p.explicit);
                let text = self.store.sheets[self.store.active].text.clone();
                let at = output.galley.pos_from_cursor(CCursor::new(c));
                let anchor = output.galley_pos + at.left_bottom().to_vec2() + vec2(0.0, 2.0);
                let pages = self.page_catalog(false);
                if let Some(pick) = engine::xref::at_picks(&self.engine, &text, c, &pages) {
                    // Enter accepts: choosing a page inserts `@handle.` and the
                    // variable list opens on the next key only if we keep it up.
                    self.popup = Some(Popup {
                        start: pick.start,
                        end: c,
                        items: pick.items,
                        selected: 0,
                        anchor,
                        anchored: true,
                        explicit: true,
                    });
                } else {
                    self.popup = complete::word_before(&text, c).and_then(|(start, word)| {
                        let items = complete::suggest(&word, &self.vars);
                        (!items.is_empty()).then_some(Popup {
                            start,
                            end: c,
                            items,
                            selected: 0,
                            anchor,
                            anchored: true,
                            explicit,
                        })
                    });
                }
            }
            Some(c) if self.popup.as_ref().is_some_and(|p| p.end == c) => {}
            _ => self.popup = None,
        }
        if let Some(popup) = &mut self.popup
            && !popup.anchored
            && let Some(c) = cursor
        {
            let at = output.galley.pos_from_cursor(CCursor::new(c));
            popup.anchor = output.galley_pos + at.left_bottom().to_vec2() + vec2(0.0, 2.0);
            popup.anchored = true;
        }
        if response.clicked()
            && let Some(pos) = ui.input(|i| i.pointer.interact_pos())
        {
            let cc = output.galley.cursor_from_pos(pos - output.galley_pos);
            let text = self.store.current().text.clone();
            if let Some(r) = engine::xref::ref_at(&text, cc.index.0) {
                self.pending_open = Some(r.handle);
            }
        }
        if response.hovered() {
            let menu_open = response.secondary_clicked() || response.context_menu_opened();
            self.show_hover(ui, &output.galley, output.galley_pos, menu_open);
        }
        self.rename_menu(ui, response, &output.galley, output.galley_pos);
        self.show_rename_field(ui, &output.galley, output.galley_pos);
        self.show_ref_prompt(ui, &output.galley, output.galley_pos);
        if self.rename_commit {
            self.rename_commit = false;
            self.commit_rename(ui.ctx());
        }

        if self.store.current().text.trim().is_empty() {
            let mut job = egui::text::LayoutJob::default();
            job.append(
                empty_sheet_hint(self.store.sidebar && !self.narrow(ui.ctx())),
                0.0,
                egui::TextFormat::simple(
                    FontId::proportional(theme::token::TYPE_LABEL),
                    theme.text_secondary(),
                ),
            );
            job.wrap.max_width = editor_width - theme::token::SPACE_2;
            let galley = ui.ctx().fonts_mut(|fonts| fonts.layout_job(job));
            ui.painter().galley(
                response.rect.left_top() + vec2(2.0, 2.0),
                galley,
                theme.text_secondary(),
            );
        }

        // Paint each answer at the end of its line, or on the row made for it below.
        // The column keeps them on the right; hiding it sits each one after the text.
        let origin = output.galley_pos;
        let mut line = 0;
        let rows = &output.galley.rows;
        for (i, row) in rows.iter().enumerate() {
            let last_of_line = row.ends_with_newline || i + 1 == rows.len();
            if !last_of_line {
                continue;
            }
            if let Some(Some(answer)) = answers.get(line) {
                let source = row.rect();
                let rect = answer
                    .rect(source, editor_width, inline, row_height)
                    .translate(origin.to_vec2());
                if follow
                    && self.cursor_line == Some(line)
                    && response.has_focus()
                    && !self.page_find.open
                    && rect.top() >= origin.y + source.bottom()
                {
                    let pair = rect.union(source.translate(origin.to_vec2()));
                    if pair.height() + theme::token::SPACE_2 < viewport.y {
                        ui.scroll_to_rect(pair, None);
                    }
                }
                if ui.is_rect_visible(rect) {
                    let start = origin.x + source.right() + theme::token::SPACE_2;
                    let end = rect.left() - theme::token::SPACE_2;
                    if !inline
                        && self.cursor_line == Some(line)
                        && response.has_focus()
                        && rect.top() < origin.y + source.bottom()
                        && end - start >= GAP
                    {
                        ui.painter().hline(
                            start..=end,
                            rect.bottom() - theme::token::SPACE_1,
                            egui::Stroke::new(1.0, theme.border()),
                        );
                    }
                    self.paint_result(ui, line, answer, rect, &font);
                }
            }
            line += 1;
        }
        if let Some(handle) = self.pending_open.take() {
            self.open_handle(&handle);
        }
    }

    fn paint_result(
        &mut self,
        ui: &egui::Ui,
        line: usize,
        answer: &Answer,
        bounds: Rect,
        font: &FontId,
    ) {
        let Some(result) = self.results.get(line) else {
            return;
        };
        let theme = &self.theme;
        let Answer::Text { galley, swatch } = answer else {
            if result.hint
                && !result.stale
                && let Some(note) = &result.note
            {
                ui.painter()
                    .circle_filled(bounds.center(), 3.0, theme.comment);
                ui.interact(
                    bounds,
                    ui.scope_id().with(("name-hint", line)),
                    Sense::hover(),
                )
                .on_hover_text(note);
            }
            return;
        };
        let text_pos = pos2(
            bounds.left() + swatch,
            bounds.center().y - galley.size().y / 2.0,
        );
        if result.kind == Kind::Error {
            if !result.stale && result.note.as_deref() == Some(galley.text()) {
                ui.painter().galley(text_pos, galley.clone(), theme.comment);
            }
            return;
        }
        if result.kind != Kind::Value || result.display != galley.text() {
            return;
        }
        let copied = self
            .copied
            .is_some_and(|(l, t)| l == line && t.elapsed() < COPIED_FOR);
        let color = if copied || result.stale {
            theme.dim
        } else {
            theme.accent
        };
        let rect = bounds.expand2(vec2(6.0, 1.0));
        if let Some((_, display)) = answer_to_copy(&self.results, self.results_exact, Some(line)) {
            let response = ui.interact(rect, ui.scope_id().with(("result", line)), Sense::click());
            if response.hovered() {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(4), theme.hover);
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if response.clicked() {
                ui.ctx().copy_text(display.to_string());
                self.copied = Some((line, Instant::now()));
                self.toast = Some(Toast::info("Answer copied"));
                self.focus_editor = true;
                ui.ctx().request_repaint_after(COPIED_FOR);
            }
        }
        if let Some([r, g, b]) = result.color {
            let side = font.size * 0.8;
            let square = Rect::from_min_size(
                pos2(bounds.left(), bounds.center().y - side / 2.0),
                vec2(side, side),
            );
            ui.painter()
                .rect_filled(square, CornerRadius::same(3), Color32::from_rgb(r, g, b));
            ui.painter().rect_stroke(
                square,
                CornerRadius::same(3),
                egui::Stroke::new(1.0, theme.border()),
                egui::StrokeKind::Inside,
            );
        }
        ui.painter().galley(text_pos, galley.clone(), color);
    }

    /// Pins a popup or hover card for `OMACUS_SCREENSHOT_HELP`. The editor clears
    /// `popup` when the cursor has not moved, so this runs after the editor.
    fn stage_screenshot(&mut self, ctx: &egui::Context) {
        let Ok(mode) = std::env::var("OMACUS_SCREENSHOT_HELP") else {
            return;
        };
        match mode.as_str() {
            "picker" => {
                self.popup = Some(Popup {
                    start: 0,
                    end: 0,
                    items: vec![
                        complete::Suggestion {
                            text: "@trip".into(),
                            kind: "page",
                            detail: "Trip Budget".into(),
                        },
                        complete::Suggestion {
                            text: "total".into(),
                            kind: "variable",
                            detail: "Trip Budget".into(),
                        },
                    ],
                    selected: 0,
                    anchor: pos2(360.0, 168.0),
                    anchored: true,
                    explicit: true,
                });
            }
            "hover" => {
                let token = Rect::from_min_size(pos2(300.0, 150.0), vec2(72.0, 20.0));
                paint_hover_tip(
                    ctx,
                    &self.theme,
                    token,
                    "$186",
                    &["rent + groceries".into()],
                );
            }
            _ => {}
        }
    }

    fn popup(&mut self, ctx: &egui::Context) {
        let Some(popup) = &self.popup else { return };
        let theme = &self.theme;
        let font = FontId::monospace(FONT_SIZE - 2.0);
        let mut clicked = None;
        egui::Area::new(egui::Id::unique("omacus-completions"))
            .order(Order::Foreground)
            .fixed_pos(popup.anchor)
            .show(ctx, |ui| {
                design::popup(theme).show(ui, |ui| {
                    let width = popup
                        .items
                        .iter()
                        .map(|item| {
                            item.text.chars().count()
                                + item.kind_label().chars().count()
                                + item.detail.chars().count()
                                + 6
                        })
                        .max()
                        .unwrap_or(8) as f32
                        * (FONT_SIZE - 2.0)
                        * 0.62
                        + 16.0;
                    let width = width.clamp(220.0, 520.0);
                    for (i, item) in popup.items.iter().enumerate() {
                        let (rect, resp) =
                            ui.allocate_exact_size(vec2(width, theme::token::HIT), Sense::click());
                        let selected = i == popup.selected;
                        if selected {
                            ui.painter()
                                .rect_filled(rect, design::radius_row(), theme.selection);
                        } else if resp.hovered() {
                            ui.painter()
                                .rect_filled(rect, design::radius_row(), theme.hover);
                        }
                        let color = if selected {
                            theme.accent
                        } else {
                            theme.foreground
                        };
                        ui.painter().text(
                            pos2(rect.left() + 8.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            &item.text,
                            font.clone(),
                            color,
                        );
                        let meta = format!("{} · {}", item.kind_label(), item.detail);
                        ui.painter().text(
                            pos2(rect.right() - 8.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            meta,
                            font.clone(),
                            if selected {
                                theme.foreground
                            } else {
                                theme.dim
                            },
                        );
                        if resp.clicked() {
                            clicked = Some(i);
                        }
                    }
                });
            });
        if let Some(i) = clicked {
            self.accept_completion(i);
            self.focus_editor = true;
        }
    }

    fn naming(&self) -> bool {
        self.rename.is_some()
            || self.rename_at.is_some()
            || self.rename_folder.is_some()
            || self.handle_edit.is_some()
    }

    fn pop_state(&self, value: bool, menu: bool) -> PopState {
        PopState {
            naming: self.naming(),
            menu,
            prompt: self.ref_prompt.is_some(),
            completion: self.popup.is_some(),
            value,
            typing: self.edited_at.elapsed() < HINT_IDLE,
            dialog: self.switcher.is_some()
                || self.help.is_some()
                || self.page_preview
                || self.pending_delete.is_some()
                || self.move_page.is_some()
                || self.lock_ask.is_some(),
        }
    }

    /// The value of the variable or number under the pointer.
    fn show_hover(&mut self, ui: &egui::Ui, galley: &egui::Galley, origin: Pos2, menu_open: bool) {
        if shown_pop(self.pop_state(true, menu_open)) != ShownPop::Value {
            return;
        }
        let Some(pointer) = ui.input(|i| i.pointer.hover_pos()) else {
            return;
        };
        if ui.input(|i| i.smooth_scroll_delta() != Vec2::ZERO || i.pointer.delta() != Vec2::ZERO) {
            ui.ctx().request_repaint();
            return;
        }
        let pos = pointer - origin;
        let row = galley.rows.partition_point(|row| row.max_y() < pos.y);
        if !galley
            .rows
            .get(row)
            .is_some_and(|row| row.rect().expand(3.0).contains(pos.to_pos2()))
        {
            return;
        }
        let cc = galley.cursor_from_pos(pos);
        let Some(hit) = self.lookup_hover(cc.index.0) else {
            return;
        };
        let start = galley.pos_from_cursor(CCursor::new(hit.start));
        let end = galley.pos_from_cursor(CCursor::new(hit.end));
        let rect = Rect::from_min_max(
            origin + start.left_top().to_vec2(),
            origin + end.right_bottom().to_vec2(),
        )
        .expand(3.0);
        if !rect.contains(pointer) {
            return;
        }
        let mut extras = Vec::new();
        if let Some(title) = hit
            .source_title
            .as_deref()
            .filter(|title| !title.is_empty())
        {
            extras.push(hover_from_line(title));
        } else if let Some(handle) = hit
            .source_handle
            .as_deref()
            .filter(|handle| !handle.is_empty())
        {
            extras.push(hover_from_line(&format!("@{handle}")));
        }
        match hit.used_by {
            0 => {}
            1 => extras.push("Used by 1 other page".to_string()),
            n => extras.push(format!("Used by {n} other pages")),
        }
        let tip = paint_hover_tip(ui.ctx(), &self.theme, rect, &hit.value, &extras);
        if let Some(handle) = hit.source_handle.clone()
            && ui.input(|i| i.pointer.any_click())
            && tip.contains(pointer)
        {
            self.pending_open = Some(handle);
        }
    }

    fn open_rename(&mut self, cursor: usize) {
        let text = self.store.current().text.clone();
        let Some(binding) = engine::rename::binding_at(&text, cursor) else {
            return;
        };
        self.popup = None;
        self.ref_prompt = None;
        self.ref_base = None;
        self.ref_dismissed = false;
        self.focus_editor = false;
        self.rename = Some(RenameSession {
            cursor,
            token_start: binding.token_start,
            buffer: binding.name,
            error: None,
            focus: true,
        });
    }

    fn rename_menu(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        galley: &egui::Galley,
        origin: Pos2,
    ) {
        if response.secondary_clicked()
            && let Some(pos) = ui.input(|i| i.pointer.interact_pos())
        {
            let cc = galley.cursor_from_pos(pos - origin);
            self.rename_menu_at = Some(cc.index.0);
        }
        if self.rename.is_some() {
            self.rename_menu_at = None;
            return;
        }
        let menu_at = self.rename_menu_at;
        let text = self.store.current().text.clone();
        let on_name = menu_at.is_some_and(|at| engine::rename::binding_at(&text, at).is_some());
        if !on_name {
            return;
        }
        let mut chosen = None;
        response.context_menu(|ui| {
            if ui
                .add(egui::Button::new("Rename variable").shortcut_text("F2"))
                .clicked()
            {
                chosen = menu_at;
            }
        });
        if let Some(at) = chosen {
            self.open_rename(at);
        }
    }

    fn show_rename_field(&mut self, ui: &egui::Ui, galley: &egui::Galley, origin: Pos2) {
        let Some(session) = &self.rename else {
            return;
        };
        let start = galley.pos_from_cursor(CCursor::new(session.token_start));
        let pos = origin + start.left_bottom().to_vec2() + vec2(0.0, 4.0);
        let theme = self.theme.clone();
        let mut buffer = session.buffer.clone();
        let error = session.error.clone();
        let focus = session.focus;
        let blurb = error.is_none().then(|| {
            engine::xref::rename_preview(
                &self.page_catalog(true),
                self.store.active,
                session.cursor,
                &session.buffer,
            )
        });
        let mut written = None;
        egui::Area::new(egui::Id::unique("omacus-rename"))
            .order(Order::Foreground)
            .fixed_pos(pos)
            .interactable(true)
            .show(ui.ctx(), |ui| {
                design::field(&theme).show(ui, |ui| {
                    let width = (buffer.chars().count().max(8) as f32) * 10.0 + 12.0;
                    let chars = buffer.chars().count();
                    let out = TextEdit::singleline(&mut buffer)
                        .id(egui::Id::unique("omacus-rename-field"))
                        .font(FontId::monospace(FONT_SIZE))
                        .desired_width(width.clamp(96.0, 280.0))
                        .hint_text("New name")
                        .show(ui);
                    place_name_caret(ui.ctx(), &out, chars, focus);
                    if let Some(err) = &error {
                        ui.label(egui::RichText::new(err).size(12.5).color(theme.danger()));
                    } else if let Some(Some(blurb)) = &blurb {
                        ui.label(egui::RichText::new(blurb).size(12.0).color(theme.dim));
                    }
                });
                written = Some(buffer);
            });
        if let Some(session) = &mut self.rename {
            if let Some(buffer) = written {
                session.buffer = buffer;
            }
            session.focus = false;
        }
    }

    fn show_ref_prompt(&mut self, ui: &egui::Ui, galley: &egui::Galley, origin: Pos2) {
        if self.rename.is_some() {
            return;
        }
        let Some(prompt) = self.ref_prompt.clone() else {
            return;
        };
        let at = self.store.current().cursor;
        let pos = galley.pos_from_cursor(CCursor::new(at));
        let anchor = origin + pos.left_bottom().to_vec2() + vec2(0.0, 6.0);
        let theme = self.theme.clone();
        let mut apply = false;
        let mut dismiss = false;
        egui::Area::new(egui::Id::unique("omacus-ref-prompt"))
            .order(Order::Foreground)
            .fixed_pos(anchor)
            .interactable(true)
            .show(ui.ctx(), |ui| {
                design::popup_pad(&theme, Margin::symmetric(8, 4)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if prompt.apply {
                            if design::primary(ui, &theme, &prompt.label).clicked() {
                                apply = true;
                            }
                        } else {
                            ui.label(
                                egui::RichText::new(&prompt.label)
                                    .size(13.0)
                                    .color(theme.danger()),
                            );
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Dismiss").size(12.5).color(theme.dim),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            dismiss = true;
                        }
                    });
                });
            });
        if apply {
            self.apply_ref_prompt(ui.ctx());
        } else if dismiss {
            self.ref_prompt = None;
            self.ref_dismissed = true;
        }
    }

    fn note_definition_edit(&mut self, before: &str, after: &str) {
        if self.rename.is_some() {
            return;
        }
        let continued = self.ref_base.is_some();
        let base = self.ref_base.clone().unwrap_or_else(|| before.to_string());
        if let Some(edit) = engine::rename::definition_change(&base, after) {
            if !continued {
                self.ref_dismissed = false;
            }
            self.ref_base = Some(base);
            let mut prompt = ref_prompt_from(edit);
            self.note_foreign_uses(&mut prompt);
            self.ref_prompt = (!self.ref_dismissed).then_some(prompt);
        } else if let Some(edit) = engine::rename::definition_change(before, after) {
            self.ref_dismissed = false;
            self.ref_base = Some(before.to_string());
            let mut prompt = ref_prompt_from(edit);
            self.note_foreign_uses(&mut prompt);
            self.ref_prompt = Some(prompt);
        } else {
            self.ref_base = None;
            self.ref_dismissed = false;
            self.ref_prompt = None;
        }
    }

    fn commit_rename(&mut self, ctx: &egui::Context) {
        let Some(session) = self.rename.clone() else {
            return;
        };
        let pages = self.page_catalog(true);
        let source = self.store.active;
        match engine::xref::propagate_rename(&pages, source, session.cursor, &session.buffer) {
            Ok(done) => {
                self.apply_propagation(ctx, &done);
                if let Some(cursor) = done.cursor {
                    self.pending_cursor = Some(cursor);
                }
                self.rename = None;
                self.ref_prompt = None;
                self.ref_base = None;
                self.ref_dismissed = false;
                self.focus_editor = true;
            }
            Err(engine::rename::RenameFail::NotAVariable) => {
                self.rename = None;
                self.focus_editor = true;
            }
            Err(err) => {
                if let Some(session) = &mut self.rename {
                    session.error = Some(err.message());
                    session.focus = true;
                }
            }
        }
    }

    fn apply_ref_prompt(&mut self, ctx: &egui::Context) {
        let Some(prompt) = self.ref_prompt.take() else {
            return;
        };
        self.ref_base = None;
        self.ref_dismissed = false;
        if !prompt.apply {
            return;
        }
        let old = self.store.current().text.clone();
        let spans: Vec<engine::rename::Span> = prompt
            .spans
            .iter()
            .map(|(start, end)| engine::rename::Span {
                start: *start,
                end: *end,
            })
            .collect();
        let text = engine::rename::rewrite(&old, &spans, &prompt.new_name);
        let handle = self.store.current().handle.clone();
        let (text, _) =
            engine::xref::rewrite_var_refs(&text, &handle, &prompt.old_name, &prompt.new_name);
        let mut edits = Vec::new();
        if text != old {
            edits.push(engine::xref::PageEdit {
                id: self.store.current().id.clone(),
                index: self.store.active,
                text,
                handle: handle.clone(),
            });
        }
        let pages = self.page_catalog(true);
        for (index, page) in pages.iter().enumerate() {
            if page.handle.eq_ignore_ascii_case(&handle) {
                continue;
            }
            let (text, n) = engine::xref::rewrite_var_refs(
                &page.text,
                &handle,
                &prompt.old_name,
                &prompt.new_name,
            );
            if n == 0 || page.locked || page.elsewhere {
                continue;
            }
            edits.push(engine::xref::PageEdit {
                id: page.id.clone(),
                index,
                text,
                handle: page.handle.clone(),
            });
        }
        self.apply_propagation(
            ctx,
            &engine::xref::Propagation {
                edits,
                here: prompt.spans.len(),
                elsewhere: 0,
                skipped_locked: 0,
                skipped_elsewhere: 0,
                blurb: prompt.label,
                cursor: None,
            },
        );
        self.focus_editor = true;
    }

    /// Count `@handle.old` on other pages and fold that into the prompt.
    fn note_foreign_uses(&mut self, prompt: &mut RefPrompt) {
        if prompt.collision {
            return;
        }
        let handle = self.store.current().handle.clone();
        let pages = self.page_catalog(true);
        let mut elsewhere = 0;
        let mut skipped_locked = 0;
        let mut skipped_elsewhere = 0;
        for page in &pages {
            if page.handle.eq_ignore_ascii_case(&handle) {
                continue;
            }
            let (_, n) = engine::xref::rewrite_var_refs(
                &page.text,
                &handle,
                &prompt.old_name,
                &prompt.new_name,
            );
            if n == 0 {
                continue;
            }
            if page.locked {
                skipped_locked += 1;
            } else if page.elsewhere {
                skipped_elsewhere += 1;
            } else {
                elsewhere += n;
            }
        }
        if elsewhere == 0 && skipped_locked == 0 && skipped_elsewhere == 0 {
            return;
        }
        prompt.label = engine::xref::rename_blurb(
            &prompt.old_name,
            &prompt.new_name,
            prompt.spans.len(),
            elsewhere,
            skipped_locked,
            skipped_elsewhere,
        );
        if elsewhere > 0 {
            prompt.apply = true;
        }
    }

    /// Switch to the page named `handle`, or open it from Recently deleted.
    fn open_handle(&mut self, handle: &str) {
        if let Some(i) = self
            .store
            .sheets
            .iter()
            .position(|s| s.handle.eq_ignore_ascii_case(handle))
        {
            self.preview = None;
            if i != self.store.active {
                self.store.select(i);
                self.sheet_switched();
            }
            return;
        }
        self.refresh_trash(false);
        if let Some(item) = self
            .trash
            .iter()
            .find(|t| t.handle.eq_ignore_ascii_case(handle))
        {
            self.open_preview(item.id.clone());
        }
    }

    /// After the editor undoes back to the text from before a cross-page rename,
    /// put the other pages back too. That is one undo step.
    fn note_cross_undo(&mut self) {
        let Some(undo) = &self.cross_undo else {
            return;
        };
        if self.store.current().id != undo.id || !undo.armed {
            return;
        }
        if self.store.current().text != undo.before_text {
            return;
        }
        let undo = self.cross_undo.take().expect("just checked");
        let id = undo.id.clone();
        let before_handle = undo.before_handle.clone();
        self.restore_cross_pages(&undo);
        if self.store.current().id == id && self.store.current().handle != before_handle {
            self.store.remember_handle(&id, &before_handle);
        }
        self.toast = None;
        self.trash_at = None;
        self.evaluate();
        self.touched();
    }

    fn restore_cross_pages(&mut self, undo: &CrossUndo) {
        for (id, text, handle) in &undo.others {
            if let Some(sheet) = self.store.sheets.iter_mut().find(|s| &s.id == id)
                && &sheet.text != text
            {
                sheet.text = text.clone();
                sheet.mark_dirty();
            }
            let now = self
                .store
                .sheets
                .iter()
                .find(|s| &s.id == id)
                .map(|s| s.handle.clone());
            if now.as_deref() != Some(handle.as_str()) {
                self.store.remember_handle(id, handle);
            }
            self.store.rewrite_saved(id, text, handle);
        }
    }

    /// Write a rename or handle change onto every page it touched.
    fn apply_propagation(&mut self, ctx: &egui::Context, done: &engine::xref::Propagation) {
        if done.edits.is_empty() {
            return;
        }
        let active = self.store.active;
        let active_id = self.store.sheets[active].id.clone();
        let before_text = self.store.sheets[active].text.clone();
        let before_handle = self.store.sheets[active].handle.clone();
        let mut others = Vec::new();
        for edit in &done.edits {
            if edit.id == active_id {
                continue;
            }
            if let Some(sheet) = self.store.sheets.iter().find(|s| s.id == edit.id) {
                others.push((sheet.id.clone(), sheet.text.clone(), sheet.handle.clone()));
            } else if let Some(sheet) = self
                .store
                .pending_sheets()
                .iter()
                .find(|sheet| sheet.id == edit.id)
            {
                others.push((sheet.id.clone(), sheet.text.clone(), sheet.handle.clone()));
            } else if let Some(item) = self.trash.iter().find(|t| t.id == edit.id) {
                others.push((item.id.clone(), item.text.clone(), item.handle.clone()));
            }
        }
        let mut after_text = before_text.clone();
        let mut current_text_changed = false;
        for edit in &done.edits {
            if edit.id == active_id {
                if self.store.sheets[active].text != edit.text {
                    self.store.sheets[active].text = edit.text.clone();
                    self.store.sheets[active].mark_dirty();
                    after_text = edit.text.clone();
                    current_text_changed = true;
                }
                if self.store.sheets[active].handle != edit.handle {
                    self.store.remember_handle(&edit.id, &edit.handle);
                }
            } else if self.store.sheets.iter().any(|s| s.id == edit.id) {
                if let Some(sheet) = self.store.sheets.iter_mut().find(|s| s.id == edit.id)
                    && sheet.text != edit.text
                {
                    sheet.text = edit.text.clone();
                    sheet.mark_dirty();
                }
                let now = self
                    .store
                    .sheets
                    .iter()
                    .find(|s| s.id == edit.id)
                    .map(|s| s.handle.clone());
                if now.as_deref() != Some(edit.handle.as_str()) {
                    self.store.remember_handle(&edit.id, &edit.handle);
                }
            } else {
                self.store.rewrite_saved(&edit.id, &edit.text, &edit.handle);
            }
        }
        self.cross_undo = Some(CrossUndo {
            id: active_id,
            before_text: before_text.clone(),
            before_handle,
            after_text,
            others,
            armed: true,
        });
        if current_text_changed {
            self.push_editor_undo(ctx, &before_text);
        } else {
            self.toast = Some(Toast::undo(done.blurb.clone()));
        }
        self.trash_at = None;
        self.evaluate();
        self.touched();
    }

    /// Toast Undo, when the page on screen did not change and the editor has
    /// nothing to undo.
    fn restore_cross_undo(&mut self) {
        let Some(undo) = self.cross_undo.take() else {
            return;
        };
        let id = undo.id.clone();
        let before_text = undo.before_text.clone();
        let after_text = undo.after_text.clone();
        let before_handle = undo.before_handle.clone();
        if let Some(sheet) = self.store.sheets.iter_mut().find(|s| s.id == id)
            && before_text != after_text
            && sheet.text == after_text
        {
            sheet.text = before_text;
            sheet.mark_dirty();
        }
        let now = self
            .store
            .sheets
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.handle.clone());
        if now.as_deref() != Some(before_handle.as_str()) {
            self.store.remember_handle(&id, &before_handle);
        }
        self.restore_cross_pages(&undo);
        self.trash_at = None;
        self.evaluate();
        self.touched();
    }

    fn show_handle(&mut self, ctx: &egui::Context) {
        let Some(edit) = &self.handle_edit else {
            return;
        };
        let Some(index) = self.store.idx(&edit.id) else {
            self.handle_edit = None;
            self.handle_commit = false;
            self.focus_editor = true;
            return;
        };
        let theme = self.theme.clone();
        let mut buffer = edit.buffer.clone();
        let error = edit.error.clone();
        let focus = edit.focus;
        let current = self.store.sheets[index].handle.clone();
        let title = self.store.sheets[index].title();
        let pages = self.page_catalog(true);
        let blurb = if buffer.trim().eq_ignore_ascii_case(&current) {
            None
        } else {
            match engine::xref::propagate_handle(&pages, index, &buffer) {
                Ok(done) => Some(done.blurb),
                Err(err) => Some(err.message()),
            }
        };
        let mut save = false;
        let mut cancel = false;
        let frame = design::dialog(&theme);
        let modal = egui::Modal::new(egui::Id::unique("omacus-handle"))
            .frame(frame)
            .backdrop_color(design::backdrop(&theme))
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(
                    egui::RichText::new(format!("Handle for \u{201c}{title}\u{201d}"))
                        .size(theme::token::TYPE_TITLE)
                        .color(theme.foreground),
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(
                        "Other pages read this page as @handle.name. Renaming the page leaves the handle as it is.",
                    )
                    .size(13.0)
                    .color(theme.dim),
                );
                ui.add_space(10.0);
                let chars = buffer.chars().count();
                let out = TextEdit::singleline(&mut buffer)
                    .id(egui::Id::unique("omacus-handle-field"))
                    .font(FontId::monospace(FONT_SIZE))
                    .desired_width(ui.available_width())
                    .hint_text("handle")
                    .show(ui);
                place_name_caret(ui.ctx(), &out, chars, focus);
                if let Some(note) = error.as_ref().or(blurb.as_ref()) {
                    ui.add_space(6.0);
                    let bad = error.is_some()
                        || note.contains("already used")
                        || note.contains("letters and digits");
                    ui.label(
                        egui::RichText::new(note)
                            .size(12.5)
                            .color(if bad { theme.danger() } else { theme.dim }),
                    );
                }
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    save = design::primary(ui, &theme, "Save").clicked();
                    cancel = design::quiet(ui, &theme, "Cancel").clicked();
                });
            });
        if let Some(edit) = &mut self.handle_edit {
            edit.buffer = buffer;
            edit.focus = false;
        }
        if modal.should_close() {
            cancel = true;
        }
        let commit = std::mem::take(&mut self.handle_commit) || save;
        if cancel {
            self.handle_edit = None;
            self.handle_commit = false;
            self.focus_editor = true;
        } else if commit {
            self.commit_handle(ctx, &pages, index);
        }
    }

    fn commit_handle(&mut self, ctx: &egui::Context, pages: &[engine::xref::Page], index: usize) {
        let Some(edit) = self.handle_edit.as_ref() else {
            return;
        };
        match engine::xref::propagate_handle(pages, index, &edit.buffer) {
            Ok(done) => {
                self.apply_propagation(ctx, &done);
                self.handle_edit = None;
                self.focus_editor = true;
            }
            Err(err) => {
                if let Some(edit) = &mut self.handle_edit {
                    edit.error = Some(err.message());
                    edit.focus = true;
                }
            }
        }
    }

    /// One undo step: the page as it was before this rename.
    fn push_editor_undo(&self, ctx: &egui::Context, old_text: &str) {
        let Some(id) = self.editor_id else {
            return;
        };
        let cursor = self.store.sheets[self.store.active].cursor;
        let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
        let mut undoer = state.undoer();
        undoer.add_undo(&(
            CCursorRange::one(CCursor::new(cursor)),
            old_text.to_string(),
        ));
        state.set_undoer(undoer);
        state.store(ctx, id);
    }

    fn lookup_hover(&mut self, cursor: usize) -> Option<engine::Hover> {
        if !self.hover.needs_lookup(cursor) {
            return self.hover.hit.clone();
        }
        let engine = self.engine.clone();
        let ctx = self.ctx.clone();
        let pages = self.page_catalog(false);
        let active = self.store.active;
        let (send, pending) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("omacus-hover".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let page = &pages[active];
                let hit = engine.hover_with(&page.text, cursor, &page.handle, &pages);
                if send.send(hit).is_ok() {
                    ctx.request_repaint();
                }
            });
        self.hover = HoverCache {
            cursor: Some(cursor),
            hit: None,
            pending: worker.ok().map(|_| pending),
        };
        None
    }

    /// A narrow strip when the sidebar is collapsed: the sidebar button on the top
    /// row and + under it, the logo at the bottom where the open sidebar has it.
    /// A click anywhere else on the strip opens it too.
    fn sidebar_rail(&mut self, ui: &mut egui::Ui) {
        let theme = self.theme.clone();
        let area = ui.max_rect();
        let id = ui.scope_id();
        let rail = ui.interact(area, id.with("sidebar-rail"), Sense::click());
        let x = area.left() + SIDEBAR_RAIL / 2.0;
        let toggle =
            Rect::from_center_size(pos2(x, area.top() + BAR_ROW / 2.0), Vec2::splat(ICON_BOX));
        let logo = Rect::from_center_size(pos2(x, area.bottom() - BAR_ROW / 2.0), vec2(18.0, 18.0));
        let gear_rect = Rect::from_center_size(
            pos2(x, logo.center().y - (ICON_BOX + 8.0)),
            Vec2::splat(ICON_BOX),
        );
        let sync_rect = Rect::from_center_size(
            pos2(x, gear_rect.center().y - (ICON_BOX + 8.0)),
            Vec2::splat(ICON_BOX),
        );
        let turn_on = icon_button(ui, sync_rect, id.with("rail-sync"), &theme, Icon::Cloud);
        let gear = icon_button(ui, gear_rect, id.with("rail-settings"), &theme, Icon::Gear);
        let plus = icon_button(
            ui,
            toggle.translate(vec2(0.0, ICON_BOX + 4.0)),
            id.with("rail-new"),
            &theme,
            Icon::Plus,
        );
        let painter = ui.painter();
        let color = if rail.hovered() {
            painter.rect_filled(
                toggle,
                CornerRadius::same(theme::token::RADIUS_SM),
                theme.hover,
            );
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            theme.foreground
        } else {
            theme.dim
        };
        paint_icon(painter, Icon::Sidebar, toggle.center(), color);
        painter.image(
            self.logo.small.id(),
            logo,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        if plus
            .on_hover_text(format!("New page ({})", help::keys("Ctrl+N")))
            .clicked()
        {
            self.apply(SheetAction::New);
        } else if turn_on.on_hover_text(self.sync.entry_label()).clicked() {
            self.open_sync_tab();
        } else if gear
            .on_hover_text(format!("Settings ({})", help::keys("Ctrl+,")))
            .clicked()
        {
            self.open_settings();
        } else if rail
            .on_hover_text(format!("Expand sidebar ({})", help::keys("Ctrl+B")))
            .clicked()
        {
            self.toggle_sidebar(ui.ctx());
        }
    }

    fn show_page_preview(&mut self, ui: &mut egui::Ui) {
        let theme = self.theme.clone();
        let (text, results) = if let Some(id) = &self.preview {
            let text = self
                .trash
                .iter()
                .find(|t| &t.id == id)
                .map(|t| t.text.clone())
                .unwrap_or_default();
            let results = self.engine.eval_document(&text);
            (text, results)
        } else {
            (self.store.current().text.clone(), self.results.clone())
        };
        let title = crate::sheets::heading_of(&text);
        let column = !self.settings.hide_answers;
        let ready = self.preview.is_some() || self.results_exact;
        if let Some(action) = preview::show(ui, &theme, &text, &results, column, ready) {
            match action {
                preview::Action::Close => {
                    self.page_preview = false;
                    self.focus_editor = true;
                }
                preview::Action::Print => {
                    match pdf::print_preview(&title, &preview::blocks(&text, &results), column) {
                        Ok(_) => {
                            self.toast = Some(Toast::info("Opened the preview to print"));
                        }
                        Err(e) => self.toast = Some(Toast::error(e)),
                    }
                }
                preview::Action::Export => {
                    self.begin_export(&title, preview::blocks(&text, &results));
                }
                preview::Action::Copy(text) => {
                    self.toast = Some(Toast::info(format!("Copied {text}")));
                }
            }
        }
    }

    fn preview_sheet(&mut self, ui: &mut egui::Ui, item: &Trashed) {
        let theme = self.theme.clone();
        let heading = if item.locked {
            crate::sheets::LOCKED_TITLE.to_string()
        } else {
            heading_of(&item.text)
        };
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(heading)
                    .size(theme::token::TYPE_TITLE)
                    .color(theme.foreground),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let forever = ui.add(
                    egui::Button::new(
                        egui::RichText::new("Delete forever")
                            .size(theme::token::TYPE_BODY)
                            .color(theme.danger()),
                    )
                    .frame(false),
                );
                let restore = design::primary(ui, &theme, "Restore");
                if forever.clicked() {
                    self.trash_purge = Some(TrashPurge::Page(item.id.clone()));
                }
                if restore.clicked() {
                    let id = item.id.clone();
                    self.restore_trashed(&id);
                }
            });
        });
        ui.label(
            egui::RichText::new("Recently deleted. This copy is read-only.")
                .size(12.5)
                .color(theme.comment),
        );
        ui.add_space(8.0);
        if item.locked {
            ui.label(
                egui::RichText::new(
                    "This page is locked. Restore it and enter the password to read it.",
                )
                .size(13.5)
                .color(theme.dim),
            );
            return;
        }
        let mut text = item.text.clone();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                TextEdit::multiline(&mut text)
                    .interactive(false)
                    .font(FontId::monospace(FONT_SIZE))
                    .desired_width(ui.available_width())
                    .frame(Frame::NONE)
                    .show(ui);
            });
    }

    fn export_dir(&self) -> std::path::PathBuf {
        self.settings
            .export_dir
            .clone()
            .unwrap_or_else(pdf::default_export_dir)
    }

    fn begin_export(&mut self, title: &str, blocks: Vec<omacus_engine::markdown::Block>) {
        let dir = self.export_dir();
        let path = pdf::export_path(&dir, title);
        let column = !self.settings.hide_answers;
        let file_name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Page.pdf".into());
        let folder_label = pdf::folder_label(&dir);
        let pending = PendingExport {
            path: path.clone(),
            folder_label,
            file_name,
            title: title.to_string(),
            blocks,
            column,
        };
        if pdf::needs_replace_prompt(path.exists(), self.settings.replace_exports) {
            self.pending_export = Some(pending);
            self.focus_editor = false;
        } else {
            self.write_export(pending);
        }
    }

    fn commit_export(&mut self) {
        if let Some(pending) = self.pending_export.take() {
            self.write_export(pending);
        }
    }

    fn write_export(&mut self, pending: PendingExport) {
        let dir = pending
            .path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| pending.path.clone());
        match pdf::write(
            &pending.title,
            &pending.blocks,
            &pending.path,
            pending.column,
        ) {
            Ok(()) => {
                self.toast = Some(Toast::saved(
                    format!("Saved {} in {}", pending.file_name, pending.folder_label),
                    dir,
                ));
            }
            Err(e) => self.toast = Some(Toast::error(e)),
        }
    }

    fn show_replace(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending_export else {
            return;
        };
        let file_name = pending.file_name.clone();
        let folder_label = pending.folder_label.clone();
        let theme = self.theme.clone();
        let mut replace = false;
        let mut cancel = false;
        let frame = design::dialog(&theme);
        let modal = egui::Modal::new(egui::Id::unique("omacus-replace"))
            .frame(frame)
            .backdrop_color(design::backdrop(&theme))
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(
                    egui::RichText::new(format!(
                        "{file_name} already exists in {folder_label}. Replace it?"
                    ))
                    .size(theme::token::TYPE_TITLE)
                    .color(theme.foreground),
                );
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    replace = design::primary(ui, &theme, "Replace").clicked();
                    cancel = design::quiet(ui, &theme, "Cancel").clicked();
                });
            });
        if modal.should_close() {
            cancel = true;
        }
        if replace {
            self.commit_export();
        } else if cancel {
            self.pending_export = None;
            self.focus_editor = true;
        }
    }

    fn show_delete(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending_delete else {
            return;
        };
        let (title, detail) = match pending {
            PendingDelete::Page(id) => {
                let Some(i) = self.store.idx(id) else {
                    self.pending_delete = None;
                    self.focus_editor = true;
                    return;
                };
                (
                    self.store.sheets[i].title(),
                    "It's moved to Recently deleted, in the sidebar and the page switcher.",
                )
            }
            PendingDelete::Folder(id) => {
                let Some(name) = self.store.folder_name(id) else {
                    self.pending_delete = None;
                    return;
                };
                (
                    name,
                    "Pages inside move to Recently deleted, where they can be restored.",
                )
            }
        };
        let theme = self.theme.clone();
        let mut delete = false;
        let mut cancel = false;
        let frame = design::dialog(&theme);
        let modal = egui::Modal::new(egui::Id::unique("omacus-delete"))
            .frame(frame)
            .backdrop_color(design::backdrop(&theme))
            .show(ctx, |ui| {
                ui.set_width(340.0);
                ui.label(
                    egui::RichText::new(format!("Delete \u{201c}{title}\u{201d}?"))
                        .size(theme::token::TYPE_TITLE)
                        .color(theme.foreground),
                );
                ui.add_space(6.0);
                ui.label(egui::RichText::new(detail).size(13.0).color(theme.dim));
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    delete = design::danger(ui, &theme, "Delete").clicked();
                    cancel = design::quiet(ui, &theme, "Cancel").clicked();
                });
            });
        if modal.should_close() {
            cancel = true;
        }
        if delete {
            self.commit_delete();
        } else if cancel {
            self.pending_delete = None;
            self.focus_editor = true;
        }
    }

    /// The same line was changed in two places. One question, two actions.
    fn show_pick(&mut self, ctx: &egui::Context) {
        let Some(conflict) = self.store.line_conflicts().into_iter().next() else {
            return;
        };
        let sealed = conflict.line_id == "body"
            || conflict.ours.starts_with("OMACUS-LOCK/")
            || conflict.theirs.starts_with("OMACUS-LOCK/");
        let (title, detail, keep_label, other_label) = if sealed {
            (
                "Pick one copy",
                "This locked page was changed in two places.",
                "Keep this copy",
                "Use the other copy",
            )
        } else {
            (
                "Pick one line",
                "This line was changed in two places.",
                "Keep this line",
                "Use the other line",
            )
        };
        let theme = self.theme.clone();
        let ours = conflict.ours.clone();
        let theirs = conflict.theirs.clone();
        let mut keep = false;
        let mut other = false;
        let frame = design::dialog(&theme);
        let modal = egui::Modal::new(egui::Id::unique("omacus-pick"))
            .frame(frame)
            .backdrop_color(design::backdrop(&theme))
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(
                    egui::RichText::new(title)
                        .size(theme::token::TYPE_TITLE)
                        .color(theme.foreground),
                );
                ui.add_space(6.0);
                ui.label(egui::RichText::new(detail).size(13.0).color(theme.dim));
                if !sealed {
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new("This window")
                            .size(12.0)
                            .color(theme.dim),
                    );
                    ui.label(
                        egui::RichText::new(&ours)
                            .size(theme::token::TYPE_BODY)
                            .family(egui::FontFamily::Monospace)
                            .color(theme.foreground),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("The other copy")
                            .size(12.0)
                            .color(theme.dim),
                    );
                    ui.label(
                        egui::RichText::new(&theirs)
                            .size(theme::token::TYPE_BODY)
                            .family(egui::FontFamily::Monospace)
                            .color(theme.foreground),
                    );
                }
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    keep = design::primary(ui, &theme, keep_label).clicked();
                    other = design::quiet(ui, &theme, other_label).clicked();
                });
            });
        if modal.should_close() {
            keep = true;
        }
        if keep || other {
            let page = conflict.page_id.clone();
            let line = conflict.line_id.clone();
            if self.store.pick_line(&page, &line, other && !keep) {
                self.save();
                if self.store.affects_answers(&[page]) {
                    self.evaluate();
                }
            }
        }
    }

    fn show_lock_gate(&mut self, ui: &mut egui::Ui) {
        let theme = self.theme.clone();
        ui.add_space(36.0);
        ui.label(
            egui::RichText::new("This page is locked")
                .size(18.0)
                .color(theme.foreground),
        );
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new("Enter the password to open it.")
                .size(13.5)
                .color(theme.dim),
        );
        ui.add_space(12.0);
        let mut password = self.gate_password.clone();
        let resp = ui.add(
            TextEdit::singleline(&mut password)
                .password(true)
                .hint_text("Password")
                .desired_width(280.0)
                .font(FontId::proportional(15.0)),
        );
        if std::mem::take(&mut self.focus_editor) {
            resp.request_focus();
        }
        let submit = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if password != self.gate_password {
            self.gate_error.clear();
        }
        self.gate_password = password;
        if !self.gate_error.is_empty() {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(&self.gate_error)
                    .size(theme::token::TYPE_CAPTION)
                    .color(theme.danger()),
            );
        }
        ui.add_space(10.0);
        let button = design::primary(ui, &theme, "Unlock").clicked();
        if submit || button {
            self.submit_gate();
        }
    }

    fn show_lock(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.lock_ask.clone() else {
            return;
        };
        let theme = self.theme.clone();
        let mut password = self.lock_password.clone();
        let mut confirm = self.lock_confirm.clone();
        let mut current = self.lock_current.clone();
        let error = self.lock_error.clone();
        let mut grab = self.lock_focus;
        let mut submit = false;
        let mut cancel = false;
        let (title, detail, confirm_label, fields) = match &ask {
            LockAsk::CreatePage(_) => (
                "Lock page",
                "Save this password in a password manager. A forgotten password can't be recovered.",
                "Lock",
                LockFields::New,
            ),
            LockAsk::CreateFolder(_) => (
                "Lock folder",
                "One password locks every page in this folder. Save this password in a password manager. A forgotten password can't be recovered.",
                "Lock",
                LockFields::New,
            ),
            LockAsk::UnlockFolder(_) => (
                "Unlock folder",
                "Enter the password to open the pages in this folder.",
                "Unlock",
                LockFields::Password,
            ),
            LockAsk::ChangePage(_) | LockAsk::ChangeFolder(_) => (
                "Change password",
                "A forgotten password can't be recovered.",
                "Change",
                LockFields::Change,
            ),
            LockAsk::RemovePage(_) => (
                "Remove lock",
                "Enter the password. The page stays on this device, without a lock.",
                "Remove lock",
                LockFields::Password,
            ),
            LockAsk::RemoveFolder(_) => (
                "Remove lock",
                "Pages in this folder will be stored without a password.",
                "Remove lock",
                LockFields::None,
            ),
        };
        let frame = design::dialog(&theme);
        let modal = egui::Modal::new(egui::Id::unique("omacus-lock"))
            .frame(frame)
            .backdrop_color(design::backdrop(&theme))
            .show(ctx, |ui| {
                ui.set_width(320.0);
                ui.label(
                    egui::RichText::new(title)
                        .size(theme::token::TYPE_TITLE)
                        .color(theme.foreground),
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(detail)
                        .size(theme::token::TYPE_BODY)
                        .color(theme.text_secondary()),
                );
                ui.add_space(10.0);
                let enter = match fields {
                    LockFields::None => false,
                    LockFields::Password => {
                        password_field(ui, &mut password, "Password", &mut grab)
                    }
                    LockFields::New => {
                        let first = password_field(ui, &mut password, "Password", &mut grab);
                        ui.add_space(6.0);
                        let second =
                            password_field(ui, &mut confirm, "Confirm password", &mut grab);
                        first || second
                    }
                    LockFields::Change => {
                        let first = password_field(ui, &mut current, "Current password", &mut grab);
                        ui.add_space(6.0);
                        let second = password_field(ui, &mut password, "New password", &mut grab);
                        ui.add_space(6.0);
                        let third = password_field(ui, &mut confirm, "Confirm password", &mut grab);
                        first || second || third
                    }
                };
                if !error.is_empty() {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(&error)
                            .size(theme::token::TYPE_CAPTION)
                            .color(theme.danger()),
                    );
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let remove = matches!(ask, LockAsk::RemovePage(_) | LockAsk::RemoveFolder(_));
                    submit = if remove {
                        design::danger(ui, &theme, confirm_label).clicked()
                    } else {
                        design::primary(ui, &theme, confirm_label).clicked()
                    } || enter;
                    cancel = design::quiet(ui, &theme, "Cancel").clicked();
                });
            });
        self.lock_password = password;
        self.lock_confirm = confirm;
        self.lock_current = current;
        self.lock_focus = grab;
        if modal.should_close() {
            cancel = true;
        }
        if submit {
            self.submit_lock();
        } else if cancel {
            self.lock_ask = None;
            self.pending_new = None;
            self.focus_editor = true;
        }
    }

    fn show_move(&mut self, ctx: &egui::Context) {
        let Some(page_id) = self.move_page.clone() else {
            return;
        };
        if self.store.sheets.iter().all(|s| s.id != page_id) {
            self.move_page = None;
            return;
        }
        let theme = self.theme.clone();
        let folders = self.store.folders();
        let current = self.store.folder_of(&page_id);
        let mut picked: Option<Option<String>> = None;
        let mut cancel = false;
        let frame = design::dialog_pad(&theme, Margin::symmetric(16, 14));
        let modal = egui::Modal::new(egui::Id::unique("omacus-move"))
            .frame(frame)
            .backdrop_color(design::backdrop(&theme))
            .show(ctx, |ui| {
                ui.set_width(300.0);
                ui.label(
                    egui::RichText::new("Move to folder")
                        .size(theme::token::TYPE_TITLE)
                        .color(theme.foreground),
                );
                ui.add_space(8.0);
                let root_label = if current.is_none() {
                    "No folder  ·  current"
                } else {
                    "No folder"
                };
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(root_label)
                                .size(13.5)
                                .color(theme.foreground),
                        )
                        .min_size(vec2(ui.available_width(), theme::token::HIT)),
                    )
                    .clicked()
                {
                    picked = Some(None);
                }
                if folders.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new("No folders yet. Create one from the sidebar.")
                            .size(12.5)
                            .color(theme.comment),
                    );
                }
                for folder in &folders {
                    let here = current.as_deref() == Some(folder.id.as_str());
                    let name = if here {
                        format!("{}  ·  current", folder.name)
                    } else {
                        folder.name.clone()
                    };
                    ui.add_space(2.0);
                    let pad = (folder.depth.saturating_sub(1) as f32) * 14.0;
                    ui.horizontal(|ui| {
                        if pad > 0.0 {
                            ui.add_space(pad);
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(name).size(13.5).color(theme.foreground),
                                )
                                .min_size(vec2(ui.available_width(), theme::token::HIT)),
                            )
                            .clicked()
                        {
                            picked = Some(Some(folder.id.clone()));
                        }
                    });
                }
                ui.add_space(8.0);
                cancel = design::quiet(ui, &theme, "Cancel").clicked();
            });
        if modal.should_close() {
            cancel = true;
        }
        if let Some(parent) = picked {
            let moving = current.as_deref() != parent.as_deref();
            if moving {
                let spot = match parent {
                    Some(id) => Place::Into(id),
                    None => Place::RootEnd,
                };
                self.place_page(&page_id, spot);
            }
            self.move_page = None;
            self.focus_editor = true;
        } else if cancel {
            self.move_page = None;
            self.focus_editor = true;
        }
    }

    fn show_rename(&mut self, ctx: &egui::Context) {
        let Some(rename) = self.rename_folder.clone() else {
            return;
        };
        let theme = self.theme.clone();
        let mut shown = rename.text.clone();
        let select_all = rename.select_all;
        let mut cancel = false;
        let frame = design::dialog_pad(&theme, Margin::symmetric(16, 14));
        let modal = egui::Modal::new(egui::Id::unique("omacus-rename-folder"))
            .frame(frame)
            .backdrop_color(design::backdrop(&theme))
            .show(ctx, |ui| {
                ui.set_width(300.0);
                ui.label(
                    egui::RichText::new("Rename folder")
                        .size(theme::token::TYPE_TITLE)
                        .color(theme.foreground),
                );
                ui.add_space(8.0);
                // A focused field. The page editor has given up the keyboard,
                // and only Enter and Escape are taken before this runs.
                let chars = shown.chars().count();
                let out = TextEdit::singleline(&mut shown)
                    .id(egui::Id::unique("omacus-folder-name"))
                    .font(FontId::proportional(15.0))
                    .desired_width(f32::INFINITY)
                    .show(ui);
                place_name_caret(ui.ctx(), &out, chars, select_all);
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("Enter keeps the name. Esc cancels.")
                        .size(12.0)
                        .color(theme.comment),
                );
                ui.add_space(8.0);
                cancel = design::quiet(ui, &theme, "Cancel").clicked();
            });
        if let Some(rename) = &mut self.rename_folder {
            rename.text = shown;
            rename.select_all = false;
        }
        let commit = std::mem::take(&mut self.rename_folder_commit);
        if modal.should_close() || cancel {
            self.rename_folder = None;
            self.rename_folder_commit = false;
            self.focus_editor = true;
        } else if commit && let Some(rename) = self.rename_folder.take() {
            self.store.rename_folder(&rename.id, &rename.text);
            self.touched();
            self.focus_editor = true;
        }
    }

    fn show_purge(&mut self, ctx: &egui::Context) {
        let Some(target) = &self.trash_purge else {
            return;
        };
        let (heading, description, confirm) = match target {
            TrashPurge::Page(id) => {
                let title = self
                    .trash
                    .iter()
                    .find(|item| &item.id == id)
                    .map(|item| {
                        if item.locked {
                            crate::sheets::LOCKED_TITLE.into()
                        } else {
                            heading_of(&item.text)
                        }
                    })
                    .unwrap_or_else(|| "this page".into());
                (
                    format!("Delete “{title}” forever?"),
                    "This removes the page from Recently deleted, including on devices it syncs with.",
                    "Delete forever",
                )
            }
            TrashPurge::All(_) => (
                "Empty Recently deleted?".to_string(),
                "This removes the pages from Recently deleted, including on devices they sync with.",
                "Empty Recently deleted",
            ),
        };
        let theme = self.theme.clone();
        let mut purge = false;
        let mut cancel = false;
        let frame = design::dialog(&theme);
        let modal = egui::Modal::new(egui::Id::unique("omacus-purge"))
            .frame(frame)
            .backdrop_color(design::backdrop(&theme))
            .show(ctx, |ui| {
                ui.set_width(340.0);
                ui.label(
                    egui::RichText::new(heading)
                        .size(theme::token::TYPE_TITLE)
                        .color(theme.foreground),
                );
                ui.add_space(6.0);
                ui.label(egui::RichText::new(description).size(13.0).color(theme.dim));
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    purge = design::danger(ui, &theme, confirm).clicked();
                    cancel = design::quiet(ui, &theme, "Cancel").clicked();
                });
            });
        if modal.should_close() {
            cancel = true;
        }
        if purge {
            if let Some(target) = self.trash_purge.take() {
                self.purge_trashed(target);
            }
        } else if cancel {
            self.trash_purge = None;
        }
    }
}

impl eframe::App for OmacusApp {
    #[cfg(target_os = "linux")]
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let editing = self
            .editor_id
            .is_some_and(|id| ctx.memory(|m| m.has_focus(id)));
        self.launch_chord.filter(&mut input.events, editing);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.quit_without_saving {
            return;
        }
        let ctx = ui.ctx().clone();
        self.reap_sync();
        if self.theme_from_sync {
            self.theme_from_sync = false;
            self.reload_theme(ui.ctx());
        }
        self.handle_background_updates(&ctx);
        self.take_answers();
        self.take_screenshot(&ctx);
        self.e2e_frame(&ctx);
        self.handle_shortcuts(&ctx);

        let bounds = ui.max_rect();
        let narrow = self.narrow(&ctx);
        if !narrow && self.side_drawer {
            self.side_drawer = false;
            self.focus_editor = true;
        }
        let side_frame = Frame::NONE
            .fill(self.theme.sidebar)
            .inner_margin(Margin::same(theme::token::SPACE_2 as i8));
        let drawer = self.side_drawer;
        if drawer {
            egui::Panel::left("page-drawer")
                .resizable(false)
                .exact_size((bounds.width() - SIDEBAR_RAIL).min(SIDEBAR_MAX))
                .show_separator_line(false)
                .frame(side_frame)
                .show(ui, |ui| self.sidebar(ui));
        } else if self.store.sidebar && !narrow {
            let panel = egui::Panel::left("sheets")
                .resizable(true)
                .default_size(self.store.sidebar_width)
                .min_size(SIDEBAR_MIN)
                .max_size(SIDEBAR_MAX.min(bounds.width() - MIN_NOTE))
                .show_separator_line(false)
                .frame(side_frame)
                .show(ui, |ui| self.sidebar(ui));
            self.store.set_sidebar_width(panel.response.rect.width());
        } else {
            let frame = Frame::NONE.fill(self.theme.sidebar).inner_margin(Margin {
                left: 0,
                right: 0,
                top: 8,
                bottom: 14,
            });
            self.side_scroll = SideScroll::default();
            egui::Panel::left("sheets-rail")
                .resizable(false)
                .exact_size(SIDEBAR_RAIL)
                .show_separator_line(false)
                .frame(frame)
                .show(ui, |ui| self.sidebar_rail(ui));
        }

        let frame = Frame::NONE
            .fill(self.theme.background)
            .inner_margin(if drawer {
                Margin::ZERO
            } else {
                Margin {
                    left: theme::token::SPACE_5 as i8,
                    right: theme::token::SPACE_5 as i8,
                    top: 8,
                    bottom: 20,
                }
            });
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            if drawer {
                let close = ui.interact(
                    ui.max_rect(),
                    ui.scope_id().with("back-to-page"),
                    Sense::click(),
                );
                if close.on_hover_text("Back to page (Esc)").clicked() {
                    self.toggle_sidebar(&ctx);
                }
                return;
            }
            let concealed = self
                .store
                .sheets
                .get(self.store.active)
                .is_some_and(|s| self.store.concealed(&s.id));
            if self.page_preview {
                self.show_page_preview(ui);
            } else if let Some(item) = self.current_preview() {
                self.preview_sheet(ui, &item);
            } else if concealed {
                self.show_lock_gate(ui);
            } else {
                self.sheet_bar(ui);
                self.scroll_sheet(ui);
            }
        });

        self.stage_screenshot(&ctx);
        self.popup(&ctx);
        self.show_help(&ctx);
        self.show_reset(&ctx);
        self.show_restore_backup(&ctx);
        if self.quit_without_saving {
            return;
        }
        self.show_update(&ctx);
        self.show_removal(&ctx);
        self.show_sync(&ctx);
        self.show_delete(&ctx);
        self.show_pick(&ctx);
        self.show_move(&ctx);
        self.show_lock(&ctx);
        self.show_rename(&ctx);
        self.show_handle(&ctx);
        self.show_replace(&ctx);
        self.show_purge(&ctx);
        self.show_switcher(&ctx);
        self.show_toast(&ctx);
        if !self.reset_asked && self.backup_to_restore.is_none() {
            self.pump_sync();
        }
        if self.sync_job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    // glow's `on_exit` receives the GL context. Windows enables wgpu only
    // (see Cargo.toml), and eframe's trait takes no context then.
    #[cfg(not(windows))]
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        sync::release_clipboard();
        if !self.quit_without_saving {
            self.store.lock_now();
            self.save();
        }
    }

    #[cfg(windows)]
    fn on_exit(&mut self) {
        sync::release_clipboard();
        if !self.quit_without_saving {
            self.store.lock_now();
            self.save();
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.theme.background.to_normalized_gamma_f32()
    }
}

fn show_page_find(
    ui: &mut egui::Ui,
    theme: &Theme,
    find: &mut crate::page_find::PageFind,
    page: &str,
    text: &str,
    space: Rect,
) {
    use theme::token::{
        HIT, SPACE_1, SPACE_2, SPACE_4, SPACE_6, TYPE_BODY, TYPE_CAPTION, TYPE_TITLE,
    };

    if find.page != page {
        page.clone_into(&mut find.page);
        find.index = 0;
        find.reveal = true;
    }
    let field = egui::Id::unique("find-in-page");
    if std::mem::take(&mut find.focus) {
        ui.memory_mut(|m| m.request_focus(field));
        let mut state = TextEdit::load_state(ui.ctx(), field).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::select_all_str(&find.query)));
        state.store(ui.ctx(), field);
    }
    let inline = space.width() >= HIT * 13.0;
    let controls = |ui: &mut egui::Ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(SPACE_1);
        let width = if inline {
            (space.width() - HIT * 9.0).min(HIT * 10.0)
        } else {
            ui.available_width()
        };
        let response = ui.add(
            TextEdit::singleline(&mut find.query)
                .id(field)
                .hint_text("Find in page…")
                .font(FontId::proportional(TYPE_BODY))
                .frame(Frame::NONE.inner_margin(Margin {
                    left: SPACE_6 as i8,
                    right: SPACE_2 as i8,
                    top: 0,
                    bottom: 0,
                }))
                .align(Align2::LEFT_CENTER)
                .min_size(vec2(width, HIT))
                .desired_width(width)
                .return_key(None),
        );
        let rect = response.rect;
        paint_icon(
            ui.painter(),
            Icon::Search,
            pos2(rect.left() + SPACE_4, rect.center().y),
            theme.text_secondary(),
        );
        let stroke = if response.has_focus() {
            egui::Stroke::new(1.5, theme.accent)
        } else {
            egui::Stroke::new(1.0, theme.border())
        };
        ui.painter()
            .rect_stroke(rect, design::radius_row(), stroke, egui::StrokeKind::Inside);
        if response.changed() {
            find.index = 0;
            find.reveal = true;
        }
        find.refresh(text);
        let count = find.ranges.len();
        let enter = response
            .has_focus()
            .then(|| {
                ui.input(|input| {
                    input.events.iter().find_map(|event| match event {
                        egui::Event::Key {
                            key: Key::Enter,
                            pressed: true,
                            modifiers,
                            ..
                        } => Some(*modifiers),
                        _ => None,
                    })
                })
            })
            .flatten();
        let (counter, _) = ui.allocate_exact_size(vec2(HIT * 2.0 + SPACE_4, HIT), Sense::hover());
        if !inline && ui.available_size_before_wrap().x < HIT * 2.0 + SPACE_1 {
            ui.end_row();
        }
        let arrow = |ui: &mut egui::Ui, label: &str, hint: &str| {
            ui.add_enabled(
                count > 0,
                egui::Button::new(egui::RichText::new(label).size(TYPE_TITLE))
                    .min_size(Vec2::splat(HIT)),
            )
            .on_hover_text(hint)
            .clicked()
        };
        let previous = arrow(ui, "↑", "Previous match (Shift+Enter)");
        let next = arrow(ui, "↓", "Next match (Enter)");
        if !inline && ui.available_size_before_wrap().x < HIT * 4.0 {
            ui.end_row();
        }
        let edit = ui
            .add_enabled_ui(count > 0, |ui| design::quiet(ui, theme, "Edit match"))
            .inner
            .on_hover_text(if cfg!(target_os = "macos") {
                "Select this text in the page (Cmd+Enter)"
            } else {
                "Select this text in the page (Ctrl+Enter)"
            })
            .clicked();
        let close = ui
            .add(
                egui::Button::new(egui::RichText::new("×").size(TYPE_TITLE))
                    .min_size(Vec2::splat(HIT)),
            )
            .on_hover_text("Close find (Esc)")
            .clicked();
        if close {
            find.open = false;
        } else if count > 0 && (edit || enter.is_some_and(|m| m.command)) {
            find.selection = Some(find.ranges[find.index].clone());
            find.open = false;
        } else if count > 0 && (previous || next || enter.is_some()) {
            let backwards = previous || enter.is_some_and(|m| m.shift);
            find.index = crate::page_find::step(find.index, count, backwards);
            find.reveal = true;
            if !response.has_focus() {
                response.request_focus();
            }
        }
        if !find.query.is_empty() {
            let status = if count == 0 {
                "No matches".into()
            } else {
                format!("{} of {count}", find.index + 1)
            };
            ui.painter().text(
                counter.center(),
                Align2::CENTER_CENTER,
                status,
                FontId::proportional(TYPE_CAPTION),
                theme.text_secondary(),
            );
        }
    };
    if inline {
        let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(space));
        bar.horizontal_centered(controls);
    } else {
        ui.horizontal_wrapped(controls);
        ui.add_space(SPACE_2);
    }
}

/// The actions for sheet `i`: the right-click menu, and the ⋯ on its row and above it.
fn sheet_menu(
    ui: &mut egui::Ui,
    i: usize,
    can_up: bool,
    can_down: bool,
    menu: PageMenu,
    in_set: Option<bool>,
    action: &mut Option<SheetAction>,
) {
    let item = |ui: &mut egui::Ui, text: &str, keys: Option<&str>| {
        let mut button = egui::Button::new(text);
        if let Some(k) = keys {
            button = button.shortcut_text(help::keys(k));
        }
        ui.add(button).clicked()
    };
    if item(ui, "Find in page", Some("Ctrl+F")) {
        *action = Some(SheetAction::Find(i));
    }
    if item(ui, "Rename", Some("F2")) {
        *action = Some(SheetAction::Rename);
    }
    if item(ui, "Share link", Some("Ctrl+Shift+L")) {
        *action = Some(SheetAction::Share(i));
    }
    ui.menu_button("Copy / Export", |ui| {
        if item(ui, "Copy with answers", Some("Ctrl+Shift+S")) {
            *action = Some(SheetAction::Copy(i));
        }
        if item(ui, "Copy as Markdown table", Some("Ctrl+Shift+M")) {
            *action = Some(SheetAction::CopyMarkdown(i));
        }
        if item(ui, "Preview", Some("Ctrl+P")) {
            *action = Some(SheetAction::Preview);
        }
    });
    if item(ui, "Handle\u{2026}", None) {
        *action = Some(SheetAction::Handle(i));
    }
    if can_up && item(ui, "Move up", None) {
        *action = Some(SheetAction::Move(i, -1));
    }
    if can_down && item(ui, "Move down", None) {
        *action = Some(SheetAction::Move(i, 1));
    }
    if item(ui, "Move to folder…", None) {
        *action = Some(SheetAction::MoveTo(i));
    }
    if let Some(inside) = in_set {
        let label = if inside {
            "Move to this computer"
        } else {
            "Move to My pages"
        };
        if item(ui, label, None) {
            *action = Some(SheetAction::SyncSet(i, !inside));
        }
    }
    ui.separator();
    lock_page_items(ui, i, menu, action);
    ui.separator();
    if item(ui, "Delete page", Some("Ctrl+Shift+Delete")) {
        *action = Some(SheetAction::Delete(i));
    }
}

fn lock_page_items(ui: &mut egui::Ui, i: usize, menu: PageMenu, action: &mut Option<SheetAction>) {
    let item = |ui: &mut egui::Ui, text: &str| ui.add(egui::Button::new(text)).clicked();
    // A page with no password of its own, and not inside a locked folder.
    if menu.lock.is_none() {
        if item(ui, "Lock…") {
            *action = Some(SheetAction::LockPage(i));
        }
        return;
    }
    if menu.lock == Some(true) {
        if item(ui, "Unlock…") {
            *action = Some(SheetAction::Select(i));
        }
    } else if item(ui, "Lock now") {
        *action = Some(SheetAction::LockNow);
    }
    if !menu.covered {
        if menu.lock == Some(false) && item(ui, "Change password…") {
            *action = Some(SheetAction::ChangePage(i));
        }
        if item(ui, "Remove lock…") {
            *action = Some(SheetAction::RemovePage(i));
        }
    }
}

fn folder_menu(
    ui: &mut egui::Ui,
    id: &str,
    can_nest: bool,
    lock: Option<bool>,
    any_open: bool,
    action: &mut Option<SheetAction>,
) {
    if ui.button("New page").clicked() {
        *action = Some(SheetAction::NewIn(Some(id.to_string())));
    }
    if can_nest && ui.button("New folder").clicked() {
        *action = Some(SheetAction::NewFolderAt(Some(id.to_string())));
    }
    if ui.button("Rename").clicked() {
        *action = Some(SheetAction::RenameFolder(id.to_string()));
    }
    ui.separator();
    match lock {
        None => {
            if ui.button("Lock…").clicked() {
                *action = Some(SheetAction::LockFolder(id.to_string()));
            }
        }
        Some(true) => {
            if ui.button("Unlock…").clicked() {
                *action = Some(SheetAction::UnlockFolder(id.to_string()));
            }
        }
        Some(false) => {
            if ui.button("Change password…").clicked() {
                *action = Some(SheetAction::ChangeFolder(id.to_string()));
            }
            if ui.button("Remove lock…").clicked() {
                *action = Some(SheetAction::RemoveFolder(id.to_string()));
            }
        }
    }
    if any_open && ui.button("Lock now").clicked() {
        *action = Some(SheetAction::LockNow);
    }
    ui.separator();
    if ui.button("Delete folder").clicked() {
        *action = Some(SheetAction::DeleteFolder(id.to_string()));
    }
}

enum LockFields {
    None,
    Password,
    New,
    Change,
}

/// A masked single-line field. Enter submits. `grab` focuses the first field once.
fn password_field(ui: &mut egui::Ui, text: &mut String, hint: &str, grab: &mut bool) -> bool {
    let resp = ui.add(
        TextEdit::singleline(text)
            .password(true)
            .hint_text(hint)
            .desired_width(f32::INFINITY)
            .font(FontId::proportional(15.0)),
    );
    if *grab {
        resp.request_focus();
        *grab = false;
    }
    resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

fn paint_dots(painter: &egui::Painter, center: Pos2, color: Color32) {
    for dx in [-5.0, 0.0, 5.0] {
        painter.circle_filled(center + vec2(dx, 0.0), 1.5, color);
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Icon {
    Plus,
    Sidebar,
    Gear,
    Cloud,
    Search,
}

fn e2e_write_secret(path: &std::path::Path, text: &str) -> bool {
    if let Some(parent) = path.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
        else {
            return false;
        };
        file.write_all(text.as_bytes()).is_ok()
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, text).is_ok()
    }
}

fn reset_local_files(
    root: Option<&std::path::Path>,
    settings: Option<&std::path::Path>,
) -> Result<(), String> {
    fn remove(path: &std::path::Path, directory: bool) -> Result<(), String> {
        let result = if directory {
            std::fs::remove_dir_all(path)
        } else {
            std::fs::remove_file(path)
        };
        match result {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("{}: {error}", path.display())),
        }
    }
    if let Some(root) = root {
        for file in [
            "state.json",
            "sheet.txt",
            "library.automerge",
            "sync-backup.zip",
        ] {
            remove(&root.join(file), false)?;
        }
        for folder in ["pages", "sheets", "trash", "sync"] {
            remove(&root.join(folder), true)?;
        }
    }
    if let Some(path) = settings {
        remove(path, false)?;
    }
    Ok(())
}

fn sync_dir() -> std::path::PathBuf {
    crate::sheets::data_root().unwrap_or_else(|| std::env::temp_dir().join("omacus"))
}

fn sync_origin() -> String {
    std::env::var("OMACUS_SYNC_URL").unwrap_or_else(|_| "https://sync.omacus.com".into())
}

fn local_pages(store: &Store) -> sync::LocalPages {
    let doc = store
        .directory()
        .and_then(|dir| std::fs::read(dir.join("library.automerge")).ok())
        .unwrap_or_else(|| omacus_doc::Library::new().save());
    sync::LocalPages {
        doc,
        pages: store
            .sheets
            .iter()
            .map(|sheet| (sheet.id.clone(), sheet.stored().to_string()))
            .collect(),
        locked: store
            .sheets
            .iter()
            .filter(|sheet| sheet.locked() && !sheet.revealed())
            .map(|sheet| sheet.id.clone())
            .collect(),
    }
}

fn seed_sync_screen(store: &mut Store, kind: &str) {
    let trip = "Trip Budget\nFlights $640\nHotel, 4 nights $820";
    if store.sheets.is_empty() {
        store.new_sheet(trip);
    } else {
        store.sheets[0].text = trip.into();
        store.sheets[0].mark_dirty();
    }
    if !store
        .sheets
        .iter()
        .any(|sheet| sheet.heading() == "Groceries")
    {
        store.new_sheet("Groceries\nmilk 3");
    }
    if kind == "locked" {
        store.new_sheet("Harbor notes\npier 12");
        if let Some(sheet) = store
            .sheets
            .iter()
            .find(|sheet| sheet.text.starts_with("Harbor notes"))
        {
            let id = sheet.id.clone();
            let _ = store.lock_page(&id, "harbor-secret");
        }
    }
    if kind == "waiting"
        && !store
            .sheets
            .iter()
            .any(|sheet| sheet.heading() == "Scratch")
    {
        store.new_sheet("Scratch\n");
    }
    if kind == "locked" {
        if let Some(i) = store.sheets.iter().position(|sheet| sheet.locked()) {
            store.select(i);
        }
    } else if let Some(i) = store
        .sheets
        .iter()
        .position(|sheet| sheet.heading() == "Trip Budget")
    {
        store.select(i);
    }
}

/// Drawn rather than typed, so they match each other, Share and ⋯ in any font.
pub(crate) fn paint_icon(painter: &egui::Painter, icon: Icon, c: Pos2, color: Color32) {
    let stroke = egui::Stroke::new(1.5, color);
    match icon {
        Icon::Plus => {
            painter.line_segment([c + vec2(-6.0, 0.0), c + vec2(6.0, 0.0)], stroke);
            painter.line_segment([c + vec2(0.0, -6.0), c + vec2(0.0, 6.0)], stroke);
        }
        // A window with its left panel marked off.
        Icon::Sidebar => {
            let r = Rect::from_center_size(c, vec2(16.0, 14.0));
            painter.rect_stroke(r, CornerRadius::same(3), stroke, egui::StrokeKind::Middle);
            let x = r.left() + 5.5;
            painter.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], stroke);
        }
        Icon::Search => {
            painter.circle_stroke(c + vec2(-2.0, -2.0), 4.5, stroke);
            painter.line_segment([c + vec2(1.5, 1.5), c + vec2(6.5, 6.5)], stroke);
        }
        Icon::Gear => {
            painter.circle_stroke(c, 2.5, stroke);
            let points: Vec<Pos2> = (0..32)
                .map(|i| {
                    let angle = i as f32 * std::f32::consts::TAU / 32.0;
                    let radius = if i % 4 == 0 || i % 4 == 3 { 7.5 } else { 5.7 };
                    c + vec2(angle.cos(), angle.sin()) * radius
                })
                .collect();
            painter.add(egui::Shape::closed_line(points, stroke));
        }

        Icon::Cloud => {
            painter.circle_stroke(c + vec2(-2.6, 0.6), 3.1, stroke);
            painter.circle_stroke(c + vec2(2.4, -0.6), 3.8, stroke);
            painter.line_segment([c + vec2(-5.6, 3.2), c + vec2(6.0, 3.2)], stroke);
        }
    }
}

/// An icon in a square that lights up on hover, like ⋯.
fn icon_button(
    ui: &egui::Ui,
    rect: Rect,
    id: egui::Id,
    theme: &Theme,
    icon: Icon,
) -> egui::Response {
    let resp = ui.interact(rect, id, Sense::click());
    let color = if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(theme::token::RADIUS_SM),
            theme.hover,
        );
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        theme.foreground
    } else {
        theme.dim
    };
    paint_icon(ui.painter(), icon, rect.center(), color);
    resp
}

/// "from Trip Budget" under a cross-page value, inside the same card.
fn hover_from_line(name: &str) -> String {
    format!("from {name}")
}

/// Where a hover value sits: above the token, below it when that would leave
/// the window, and shifted so the whole tip stays inside `bounds`. The tip is
/// exactly as wide as its widest line, so a long amount is never wrapped.
fn hover_tip_rect(token: Rect, text_size: Vec2, bounds: Rect) -> Rect {
    let pad = vec2(12.0, 8.0);
    let size = text_size + pad * 2.0;
    let gap = 6.0;
    let mut y = token.top() - size.y - gap;
    if y < bounds.top() {
        y = token.bottom() + gap;
    }
    if y + size.y > bounds.bottom() {
        y = (bounds.bottom() - size.y).max(bounds.top());
    }
    let mut x = token.left();
    if x + size.x > bounds.right() {
        x = bounds.right() - size.x;
    }
    if x < bounds.left() {
        x = bounds.left();
    }
    Rect::from_min_size(pos2(x, y), size)
}

fn paint_hover_tip(
    ctx: &egui::Context,
    theme: &Theme,
    token: Rect,
    value: &str,
    extras: &[String],
) -> Rect {
    let font = FontId::monospace(14.0);
    let galley =
        ctx.fonts_mut(|fonts| fonts.layout_no_wrap(value.to_string(), font.clone(), theme.accent));
    let extra: Vec<_> = extras
        .iter()
        .map(|line| {
            ctx.fonts_mut(|fonts| {
                fonts.layout_no_wrap(line.clone(), FontId::proportional(12.5), theme.dim)
            })
        })
        .collect();
    let width = extra.iter().fold(galley.size().x, |w, g| w.max(g.size().x));
    let height = galley.size().y + extra.iter().map(|g| g.size().y + 2.0).sum::<f32>();
    let bounds = ctx.content_rect().shrink(8.0);
    let tip = hover_tip_rect(token, vec2(width, height), bounds);
    let painter = ctx.layer_painter(egui::LayerId::new(
        Order::Tooltip,
        egui::Id::unique("omacus-hover"),
    ));
    painter.rect_filled(
        tip.translate(vec2(0.0, 2.0)),
        CornerRadius::same(8),
        Color32::from_black_alpha(if theme.dark { 90 } else { 32 }),
    );
    painter.rect_filled(tip, CornerRadius::same(8), theme.sidebar);
    painter.rect_stroke(
        tip,
        CornerRadius::same(8),
        egui::Stroke::new(1.0, theme.border()),
        egui::StrokeKind::Inside,
    );
    painter.galley(tip.min + vec2(12.0, 8.0), galley.clone(), theme.accent);
    let mut y = tip.min.y + 8.0 + galley.size().y;
    for galley in extra {
        y += 2.0;
        let h = galley.size().y;
        painter.galley(pos2(tip.min.x + 12.0, y), galley, theme.dim);
        y += h;
    }
    tip
}

/// The switcher opens Settings when the query is the start of that word.
/// A single letter would steal every page whose name starts with "s".
fn settings_command(query: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.len() >= 2 && "settings".starts_with(&q)
}

/// The switcher offers New folder once the query is the start of that command.
fn new_folder_command(query: &str) -> bool {
    let q = query.trim().to_lowercase();
    (q.len() >= 2 && "new folder".starts_with(&q)) || (q.len() >= 3 && "folder".starts_with(&q))
}

/// The switcher offers Move to folder… for the open page.
fn move_folder_command(query: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.len() >= 2 && "move to folder".starts_with(&q)
}

/// The switcher offers Rename variable, and shows F2 beside it.
fn rename_command(query: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.len() >= 2 && ("rename".starts_with(&q) || "rename variable".starts_with(&q))
}

/// Which floating layer may be on screen. At most one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShownPop {
    None,
    Value,
    Completion,
    Rename,
    Menu,
    Prompt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PopState {
    naming: bool,
    menu: bool,
    prompt: bool,
    completion: bool,
    value: bool,
    /// The page changed in the last moment. Value tips stay hidden.
    typing: bool,
    /// A dialog is covering the page (switcher, help, preview, delete, move, lock).
    dialog: bool,
}

fn shown_pop(state: PopState) -> ShownPop {
    if state.dialog {
        return ShownPop::None;
    }
    if state.naming {
        return ShownPop::Rename;
    }
    if state.menu {
        return ShownPop::Menu;
    }
    if state.prompt {
        return ShownPop::Prompt;
    }
    if state.completion {
        return ShownPop::Completion;
    }
    if state.value && !state.typing {
        ShownPop::Value
    } else {
        ShownPop::None
    }
}

/// Enter confirms a name and Escape cancels it. Everything else — letters,
/// digits, spaces, arrows, Home/End, Delete, copy, cut, paste — stays in
/// `events` for the text field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NameFieldKey {
    Confirm,
    Cancel,
}

fn take_name_field_key(events: &mut Vec<egui::Event>) -> Option<NameFieldKey> {
    let mut found = None;
    events.retain(|event| match event {
        egui::Event::Key {
            key: Key::Enter,
            pressed: true,
            modifiers,
            repeat,
            ..
        } if !modifiers.command && !modifiers.alt && !modifiers.shift => {
            if !repeat {
                found = Some(NameFieldKey::Confirm);
            }
            false
        }
        egui::Event::Key {
            key: Key::Escape,
            pressed: true,
            modifiers,
            repeat,
            ..
        } if modifiers.is_none() => {
            if !repeat {
                found = Some(NameFieldKey::Cancel);
            }
            false
        }
        _ => true,
    });
    found
}

/// Focus a name field once, and select its text when it has just opened.
/// Requesting focus on later frames would interrupt IME.
fn place_name_caret(
    ctx: &egui::Context,
    out: &egui::text_edit::TextEditOutput,
    chars: usize,
    select_all: bool,
) {
    if select_all || !out.response.has_focus() {
        out.response.request_focus();
    }
    if !select_all {
        return;
    }
    let mut state = out.state.clone();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(0),
        CCursor::new(chars),
    )));
    state.store(ctx, out.response.id);
}

/// The sidebar's button column: centered on the rows' ⋯, `slot` buttons in from the right.
fn icon_slot(row: Rect, slot: usize) -> Rect {
    let x = row.right() - 15.0 - slot as f32 * (ICON_BOX + 4.0);
    Rect::from_center_size(pos2(x, row.center().y), Vec2::splat(ICON_BOX))
}

#[derive(Default)]
struct SideScroll {
    synced: bool,
    offset: f32,
    visible: HashMap<egui::Id, isize>,
}

impl SideScroll {
    fn take_adjustment(&mut self, rows: impl Iterator<Item = egui::Id>) -> Option<f32> {
        let mut shifts = Vec::new();
        if self.synced && self.offset > 0.0 {
            for (index, id) in rows.enumerate() {
                if let Some(old) = self.visible.get(&id) {
                    shifts.push(index as isize - old);
                }
            }
        }
        self.synced = false;
        self.visible.clear();
        shifts.sort_unstable();
        let shift = *shifts.get(shifts.len() / 2)?;
        (shift != 0).then(|| (self.offset + shift as f32 * SIDEBAR_ROW).max(0.0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SidePass {
    All,
    Vault,
    Here,
}

impl SidePass {
    fn includes(self, grouped: bool, in_vault: bool) -> bool {
        !grouped
            || match self {
                Self::All => true,
                Self::Vault => in_vault,
                Self::Here => !in_vault,
            }
    }
}

/// The rows under My pages: each synced page, and each folder that holds one.
///
/// `pages_in` lists every page inside a folder, shown or not. A collapsed
/// folder has no page rows, and counting only the rows on screen dropped the
/// folder itself, with no row left to open it again. A folder with no pages
/// stays too, so a new folder does not disappear.
fn vault_row_indexes(
    entries: &[crate::sheets::SideEntry],
    in_vault: impl Fn(&str) -> bool,
    pages_in: impl Fn(&str) -> Vec<String>,
) -> HashSet<usize> {
    entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| match &entry.kind {
            SideKind::Page { id } => in_vault(id),
            SideKind::Folder { id, .. } => {
                let pages = pages_in(id);
                pages.is_empty() || pages.iter().any(|page| in_vault(page))
            }
        })
        .map(|(index, _)| index)
        .collect()
}

/// A vault row uses the same two-line hierarchy as the web picker.
fn vault_choice(
    ui: &mut egui::Ui,
    theme: &Theme,
    title: &str,
    detail: &str,
    selected: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
    let painter = ui.painter();
    if selected || response.hovered() {
        painter.rect_filled(
            rect,
            design::radius_row(),
            if selected {
                theme.selection
            } else {
                theme.hover
            },
        );
    }
    for (text, y, size, color) in [
        (title, 14.0, theme::token::TYPE_BODY, theme.foreground),
        (
            detail,
            33.0,
            theme::token::TYPE_CAPTION,
            theme.text_secondary(),
        ),
    ] {
        let galley = ui.ctx().fonts_mut(|f| {
            f.layout_job(sidebar_label_job(
                text,
                FontId::proportional(size),
                color,
                (rect.width() - 44.0).max(20.0),
            ))
        });
        painter.galley(
            pos2(rect.left() + 8.0, rect.top() + y - galley.size().y / 2.0),
            galley,
            color,
        );
    }
    if selected {
        let c = pos2(rect.right() - 16.0, rect.center().y);
        let stroke = egui::Stroke::new(1.5, theme.foreground);
        painter.line_segment([c + vec2(-5.0, 0.0), c + vec2(-1.0, 4.0)], stroke);
        painter.line_segment([c + vec2(-1.0, 4.0), c + vec2(6.0, -4.0)], stroke);
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            design::radius_row(),
            egui::Stroke::new(1.5, theme.accent),
            egui::StrokeKind::Inside,
        );
    }
    response
}

/// "Pages", "Recently deleted": lined up with the page names below.
fn section_label(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
    ui.painter().text(
        pos2(row.left() + 14.0, row.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(theme::token::TYPE_CAPTION),
        theme.text_muted(),
    );
}

/// A ⋯ button: brighter, with a background, when hovered or its menu is open.
fn dots_button(ui: &egui::Ui, resp: &egui::Response, theme: &Theme, open: bool) {
    let painter = ui.painter();
    if resp.hovered() || open {
        painter.rect_filled(resp.rect, design::radius_row(), theme.hover);
    }
    let color = if resp.hovered() || open {
        theme.foreground
    } else {
        theme.dim
    };
    paint_dots(painter, resp.rect.center(), color);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

fn load_logo(ctx: &egui::Context, name: &str, png: &[u8]) -> egui::TextureHandle {
    let image = image::load_from_memory(png)
        .expect("bundled icon is a valid PNG")
        .to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let pixels = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
    // Mipmaps keep it crisp at 16px.
    let options = egui::TextureOptions {
        mipmap_mode: Some(egui::TextureFilter::Linear),
        ..egui::TextureOptions::LINEAR
    };
    ctx.load_texture(format!("omacus-logo-{name}"), pixels, options)
}

fn apply_visuals(ctx: &egui::Context, theme: &Theme) {
    design::apply(ctx, theme);
}

/// JetBrains Mono ships inside the binary so Omacus looks the same everywhere.
// Stored deflated (see build.rs) and inflated once at startup.
macro_rules! font {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".deflate"))
    };
}
static UI_FONT: &[u8] = font!("Inter-Regular.ttf");
static BUNDLED_FONT: &[u8] = font!("JetBrainsMono-Regular.ttf");
static BOLD_FONT: &[u8] = font!("JetBrainsMono-Bold.ttf");
/// ₹, ₩, ₺ and the other currency signs JetBrains Mono lacks, cut from Noto Sans.
static CURRENCY_FONT: &[u8] = font!("NotoSans-Currency.ttf");
/// Emoji people type into notes ("✈ Flights").
static EMOJI_FONT: &[u8] = font!("NotoEmoji-Regular.ttf");

fn inflate(packed: &[u8]) -> FontData {
    FontData::from_owned(miniz_oxide::inflate::decompress_to_vec(packed).expect("bundled font"))
}
static ICON: &[u8] = include_bytes!("../assets/icon-256.png");

/// On Linux, honour the user's monospace font (JetBrains Mono Nerd Font on Omarchy).
#[cfg(target_os = "linux")]
fn system_font() -> Option<Vec<u8>> {
    let out = std::process::Command::new("fc-match")
        .args(["-f", "%{file}", "monospace"])
        .output()
        .ok()?;
    let path = String::from_utf8(out.stdout).ok()?;
    let path = path.trim();
    // Font collections (.ttc) need an index; skip them.
    if !(path.ends_with(".ttf") || path.ends_with(".otf")) {
        return None;
    }
    std::fs::read(path).ok()
}

#[cfg(not(target_os = "linux"))]
fn system_font() -> Option<Vec<u8>> {
    None
}

fn editor_fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let mut chain = Vec::new();
    // The user's font first, then the bundled ones for anything it lacks.
    let mut add = |name: &str, data: FontData| {
        fonts.font_data.insert(name.into(), Arc::new(data));
        chain.push(name.to_string());
    };
    if let Some(bytes) = system_font() {
        add("system", FontData::from_owned(bytes));
    }
    add("mono", inflate(BUNDLED_FONT));
    add("bold", inflate(BOLD_FONT));
    add("currency", inflate(CURRENCY_FONT));
    add("emoji", inflate(EMOJI_FONT));
    fonts.families.insert(FontFamily::Monospace, chain.clone());
    fonts
        .font_data
        .insert("inter".into(), Arc::new(inflate(UI_FONT)));
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "inter".into());
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .extend(chain.iter().cloned());
    let mut bold_chain = vec!["bold".to_string()];
    bold_chain.extend(chain.iter().cloned());
    fonts
        .families
        .insert(FontFamily::Name("bold".into()), bold_chain);
    fonts
}

enum Answer {
    Hint,
    Text {
        galley: Arc<egui::Galley>,
        swatch: f32,
    },
}

impl Answer {
    fn size(&self, row_height: f32) -> Vec2 {
        match self {
            Self::Hint => vec2(theme::token::SPACE_4, row_height),
            Self::Text { galley, swatch } => {
                vec2(galley.size().x + swatch, galley.size().y.max(row_height))
            }
        }
    }

    fn drops(&self, source: Rect, width: f32, size: Vec2) -> bool {
        source.right() + GAP + size.x > width
            || matches!(self, Self::Text { galley, .. } if galley.rows.len() > 1)
    }

    fn rect(&self, source: Rect, width: f32, inline: bool, row_height: f32) -> Rect {
        let mut size = self.size(row_height);
        let below = self.drops(source, width, size);
        let left = if !inline {
            width - size.x
        } else if below {
            0.0
        } else {
            source.right() + GAP
        };
        let top = if below {
            source.bottom()
        } else {
            size.y = source.height().max(size.y);
            source.top()
        };
        Rect::from_min_size(pos2(left, top), size)
    }
}

/// Push rows down to make a row for each answer that doesn't fit beside its line.
fn make_room_for_answers(
    galley: Arc<egui::Galley>,
    answers: &[Option<Answer>],
    wrap_width: f32,
    row_height: f32,
) -> Arc<egui::Galley> {
    let mut drops = Vec::new();
    let mut line = 0;
    for (i, row) in galley.rows.iter().enumerate() {
        if row.ends_with_newline || i + 1 == galley.rows.len() {
            if let Some(Some(answer)) = answers.get(line) {
                let size = answer.size(row_height);
                if answer.drops(row.rect(), wrap_width, size) {
                    drops.push((i, size.y));
                }
            }
            line += 1;
        }
    }
    if drops.is_empty() {
        return galley;
    }
    let mut galley = Arc::unwrap_or_clone(galley);
    let mut shift = 0.0;
    let mut next = drops.iter().peekable();
    for (i, row) in galley.rows.iter_mut().enumerate() {
        row.pos.y += shift;
        if let Some((_, height)) = next.next_if(|(index, _)| *index == i) {
            shift += height;
        }
    }
    galley.rect.max.y += shift;
    galley.mesh_bounds.max.y += shift;
    Arc::new(galley)
}

fn swatch_room(font: &FontId) -> f32 {
    font.size * 0.8 + 8.0
}

fn is_system_dark(ctx: &egui::Context) -> bool {
    ctx.system_theme().is_none_or(|t| t == egui::Theme::Dark)
}

pub fn run() -> eframe::Result {
    let fonts = std::thread::Builder::new()
        .name("omacus-fonts".into())
        .spawn(editor_fonts);
    let size = if std::env::var("OMACUS_SYNC_SCREEN").is_ok()
        || std::env::var("OMACUS_SYNC_CARD").is_ok()
        || std::env::var_os("OMACUS_E2E_SHOT_DIR").is_some()
    {
        Vec2::new(1280.0, 800.0)
    } else {
        Vec2::new(980.0, 600.0)
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("omacus")
            .with_title("Omacus")
            .with_inner_size(size)
            .with_min_inner_size(Vec2::new(420.0, 220.0))
            .with_icon(eframe::icon_data::from_png_bytes(ICON).unwrap_or_default()),
        #[cfg(windows)]
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "Omacus",
        options,
        Box::new(move |cc| {
            let fonts = fonts
                .ok()
                .and_then(|job| job.join().ok())
                .unwrap_or_else(editor_fonts);
            Ok(Box::new(OmacusApp::new(cc, fonts)))
        }),
    )
}

#[cfg(target_os = "linux")]
enum LaunchChord {
    Inactive,
    AwaitingModifiers,
    InheritedCtrlAlt,
}

#[cfg(target_os = "linux")]
impl LaunchChord {
    fn filter(&mut self, events: &mut [egui::Event], editing: bool) {
        use egui::Event;
        for event in events {
            match event {
                Event::WindowFocused(true) => *self = Self::AwaitingModifiers,
                Event::ModifiersChanged(m)
                    if matches!(self, Self::AwaitingModifiers) && m.ctrl && m.alt && !m.shift =>
                {
                    *self = Self::InheritedCtrlAlt;
                }
                Event::ModifiersChanged(m) if matches!(self, Self::InheritedCtrlAlt) && m.ctrl => {}
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if matches!(self, Self::InheritedCtrlAlt)
                    && editing
                    && modifiers.ctrl
                    && !modifiers.shift
                    && matches!(key.name().as_bytes(), [b'0'..=b'9']) =>
                {
                    *event = Event::Text(key.name().into());
                }
                Event::ModifiersChanged(_)
                | Event::WindowFocused(false)
                | Event::Key { pressed: true, .. }
                | Event::PointerButton { pressed: true, .. } => *self = Self::Inactive,
                _ => {}
            }
        }
    }
}

/// Ctrl/Cmd+J toggles the switcher on the key press only. Ctrl/Cmd+Alt+Up/Down
/// walks sheets and may repeat. Escape dismisses; it does not quit. Ctrl+P
/// opens the rendered preview.
fn shortcut_for(command: bool, alt: bool, shift: bool, key: Key, repeat: bool) -> Option<Shortcut> {
    match key {
        Key::Escape if !command && !alt && !shift && !repeat => Some(Shortcut::Dismiss),
        Key::F if command && !alt && !shift && !repeat => Some(Shortcut::FindPage),
        Key::J if command && !alt && !shift && !repeat => Some(Shortcut::ToggleSwitcher),
        Key::ArrowUp if command && alt && !shift => Some(Shortcut::PrevSheet),
        Key::ArrowDown if command && alt && !shift => Some(Shortcut::NextSheet),
        Key::Q | Key::W if command && !alt && !shift && !repeat => Some(Shortcut::Quit),
        // Ctrl+, opens settings. Ctrl+\ hides the answers column. Ctrl+P previews.
        Key::Comma if command && !alt && !shift && !repeat => Some(Shortcut::Settings),
        Key::Backslash if command && !alt && !shift && !repeat => Some(Shortcut::ToggleAnswers),
        Key::P if command && !alt && !shift && !repeat => Some(Shortcut::Preview),
        _ => None,
    }
}

/// True when this press belongs to one of those shortcuts, repeats included,
/// so the editor never sees the key or the letter it would insert.
fn owns_key(command: bool, alt: bool, shift: bool, key: Key) -> bool {
    match key {
        Key::F | Key::J if command && !alt && !shift => true,
        Key::Escape if !command && !alt && !shift => true,
        Key::ArrowUp | Key::ArrowDown if command && alt && !shift => true,
        Key::Q | Key::W if command && !alt && !shift => true,
        Key::Comma | Key::Backslash | Key::P if command && !alt && !shift => true,
        _ => false,
    }
}

const PAGE_KEYS: [Key; 9] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
];

fn sheet_editor_id(page: &str) -> egui::Id {
    egui::Id::unique(("sheet", page))
}

fn page_key_event(event: &egui::Event) -> bool {
    use egui::Event;
    matches!(
        event,
        Event::Key { .. }
            | Event::Text(_)
            | Event::Paste(_)
            | Event::Cut
            | Event::Copy
            | Event::Ime(_)
    )
}

fn page_input_boundary(events: &[egui::Event], mut navigating: bool) -> Option<usize> {
    use egui::{Event, Key::*};
    let mut has_input = false;
    for (index, event) in events.iter().enumerate() {
        match event {
            Event::Key { pressed: false, .. } => continue,
            Event::Key {
                key:
                    ControlLeft | ControlRight | AltLeft | AltRight | ShiftLeft | ShiftRight | SuperLeft
                    | SuperRight,
                ..
            } => continue,
            Event::Key {
                key,
                repeat,
                modifiers,
                ..
            } if modifiers.command => {
                let chord = shortcut_for(true, modifiers.alt, modifiers.shift, *key, *repeat);
                let page = PAGE_KEYS.contains(key)
                    || matches!(key, N | Tab | PageDown | PageUp)
                    || matches!(
                        chord,
                        Some(Shortcut::ToggleSwitcher | Shortcut::NextSheet | Shortcut::PrevSheet)
                    );
                if has_input && (page || navigating && chord == Some(Shortcut::Quit)) {
                    return Some(index);
                }
                navigating |= page;
            }
            _ => {}
        }
        has_input |= page_key_event(event);
    }
    None
}

fn take_chords(events: &mut Vec<egui::Event>) -> Vec<Shortcut> {
    let mut swallow_text = false;
    let mut actions = Vec::new();
    events.retain(|event| match event {
        egui::Event::Key {
            key,
            modifiers,
            pressed,
            repeat,
            ..
        } => {
            swallow_text =
                *pressed && owns_key(modifiers.command, modifiers.alt, modifiers.shift, *key);
            if !swallow_text {
                return true;
            }
            if let Some(shortcut) = shortcut_for(
                modifiers.command,
                modifiers.alt,
                modifiers.shift,
                *key,
                *repeat,
            ) {
                actions.push(shortcut);
            }
            false
        }
        egui::Event::Text(_) => !std::mem::take(&mut swallow_text),
        _ => true,
    });
    actions
}

/// One switcher keystroke after it has been taken out of the event list.
/// A key release is never one of these: only a press, text, or paste is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum SwitcherEdit {
    Type(String),
    Backspace,
    Up,
    Down,
    Confirm,
    Close,
}

enum SwitcherOutcome {
    Stay,
    Move(isize),
    Confirm,
    Close,
}

/// The switcher must not take keyboard focus. `request_focus` interrupts IME,
/// which on Wayland drops the release of whatever key is held.
fn switcher_takes_focus() -> bool {
    false
}

/// What the sheet editor captures. Escape is included only while the switcher
/// is open, so egui does not clear focus (and move the IME cursor) on Esc.
fn sheet_event_filter(switcher_open: bool) -> egui::EventFilter {
    egui::EventFilter {
        tab: true,
        horizontal_arrows: true,
        vertical_arrows: true,
        escape: switcher_open,
    }
}

fn switcher_insertable(text: &str) -> bool {
    !text.is_empty() && text != "\n" && text != "\r"
}

fn switcher_confirm(event: &egui::Event) -> bool {
    matches!(event, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if !modifiers.command && !modifiers.alt)
}

/// Remove switcher input from `events` so the focused sheet cannot apply it too.
/// Releases are removed and produce no edit. An IME commit is used only when
/// the same batch has no plain text, so a character delivered both ways is typed once.
fn take_switcher_edits(events: &mut Vec<egui::Event>) -> Vec<SwitcherEdit> {
    let saw_text = events.iter().any(|event| match event {
        egui::Event::Text(text) => switcher_insertable(text),
        egui::Event::Paste(text) => !text.is_empty(),
        _ => false,
    });
    let mut edits = Vec::new();
    events.retain(|event| match event {
        egui::Event::Text(text) => {
            if switcher_insertable(text) {
                edits.push(SwitcherEdit::Type(text.clone()));
            }
            false
        }
        egui::Event::Paste(text) => {
            let flat = text.replace(['\r', '\n'], " ");
            if !flat.is_empty() {
                edits.push(SwitcherEdit::Type(flat));
            }
            false
        }
        egui::Event::Ime(egui::ImeEvent::Commit(text)) => {
            if !saw_text && switcher_insertable(text) {
                edits.push(SwitcherEdit::Type(text.clone()));
            }
            false
        }
        egui::Event::Ime(_) | egui::Event::Copy | egui::Event::Cut | egui::Event::PasteImage(_) => {
            false
        }
        egui::Event::MiddleClickPaste { .. } => false,
        egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => {
            match key {
                Key::Backspace if !modifiers.command && !modifiers.alt && !modifiers.mac_cmd => {
                    edits.push(SwitcherEdit::Backspace);
                }
                Key::ArrowUp if modifiers.is_none() => edits.push(SwitcherEdit::Up),
                Key::ArrowDown if modifiers.is_none() => edits.push(SwitcherEdit::Down),
                Key::Enter if switcher_confirm(event) => {
                    edits.push(SwitcherEdit::Confirm);
                }
                Key::Escape if modifiers.is_none() => edits.push(SwitcherEdit::Close),
                _ => {}
            }
            false
        }
        egui::Event::Key { pressed: false, .. } => false,
        _ => true,
    });
    edits
}

/// Apply a typing edit to the switcher query. Arrows, Enter, and Esc do not
/// change the text; the caller handles those once it knows the hit list.
fn apply_switcher_query(query: &mut String, selected: &mut usize, edit: &SwitcherEdit) {
    match edit {
        SwitcherEdit::Type(text) => {
            query.push_str(text);
            *selected = 0;
        }
        SwitcherEdit::Backspace => {
            query.pop();
            *selected = 0;
        }
        SwitcherEdit::Up | SwitcherEdit::Down | SwitcherEdit::Confirm | SwitcherEdit::Close => {}
    }
}

fn name_hint_visible(editing_line: bool, idle_for: Duration) -> bool {
    !editing_line || idle_for >= HINT_IDLE
}

fn empty_sheet_hint(sidebar_open: bool) -> &'static str {
    if sidebar_open {
        "Pages are listed on the left. Ctrl+B collapses them, and Ctrl+J jumps to one."
    } else {
        "Pages are in the sidebar. Ctrl+B expands it, or click the strip on the left. Ctrl+J jumps to one."
    }
}

/// One line, cut with … once it runs out of room. A wrapping galley is what made
/// a long name spill into the next row.
fn sidebar_label_job(
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping {
        max_width,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('\u{2026}'),
    };
    job
}

/// The orange mark on the open sheet, centered on the row.
fn sidebar_accent(row: Rect) -> Rect {
    Rect::from_center_size(pos2(row.left() + 1.5, row.center().y), vec2(3.0, 16.0))
}

enum TrashPurge {
    Page(String),
    All(Vec<String>),
}

enum TrashChoice {
    Restore,
    Forever,
}

struct RowLook<'a> {
    id: egui::Id,
    heading: &'a str,
    selected: bool,
    accent: bool,
    indent: f32,
    /// `Some(collapsed)` draws a disclosure triangle.
    chevron: Option<bool>,
    drag: bool,
    /// `Some(true)` is a closed lock, `Some(false)` an open one.
    lock: Option<bool>,
    /// Foreground text when the row is not the open page.
    bright: bool,
}

fn sidebar_row(ui: &mut egui::Ui, theme: &Theme, look: RowLook<'_>) -> egui::Response {
    let sense = if look.drag {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), SIDEBAR_ROW));
    let resp = ui.interact(rect, look.id, sense);
    let painter = ui.painter();
    if look.selected {
        painter.rect_filled(rect, design::radius_row(), theme.selection);
        if look.accent {
            painter.rect_filled(sidebar_accent(rect), CornerRadius::same(2), theme.accent);
        }
    } else if resp.hovered() {
        painter.rect_filled(rect, design::radius_row(), theme.hover);
    }
    if resp.has_focus() {
        painter.rect_stroke(
            rect,
            design::radius_row(),
            egui::Stroke::new(1.5, theme.accent),
            egui::StrokeKind::Inside,
        );
    }
    let color = if look.selected || look.bright {
        theme.foreground
    } else {
        theme.dim
    };
    let text_x = rect.left() + 28.0 + look.indent;
    if let Some(collapsed) = look.chevron {
        paint_chevron(
            painter,
            pos2(text_x - 16.0, rect.center().y),
            collapsed,
            color,
        );
    }
    let lock_room = if look.lock.is_some() { 18.0 } else { 0.0 };
    let text_width = (rect.right() - text_x - 30.0 - lock_room).max(24.0);
    let galley = ui.ctx().fonts_mut(|f| {
        f.layout_job(sidebar_label_job(
            look.heading,
            FontId::proportional(14.0),
            color,
            text_width,
        ))
    });
    let elided = galley.elided;
    painter.galley(
        pos2(text_x, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    if let Some(closed) = look.lock {
        paint_lock(
            painter,
            pos2(rect.right() - 28.0, rect.center().y),
            closed,
            color,
        );
    }
    if elided {
        resp.clone().on_hover_text(look.heading.to_owned());
    }
    resp
}

pub(crate) fn paint_lock(painter: &egui::Painter, c: Pos2, closed: bool, color: Color32) {
    let stroke = egui::Stroke::new(1.3, color);
    let body = Rect::from_center_size(c + vec2(0.0, 2.2), vec2(8.0, 6.0));
    painter.rect_stroke(
        body,
        CornerRadius::same(1),
        stroke,
        egui::StrokeKind::Middle,
    );
    let left = c + vec2(-2.4, 0.0);
    let right = c + vec2(2.4, if closed { -3.2 } else { -4.6 });
    painter.line_segment([left, left + vec2(0.0, -3.2)], stroke);
    painter.line_segment([left + vec2(0.0, -3.2), right], stroke);
    painter.line_segment(
        [right, right + vec2(0.0, if closed { 3.2 } else { 2.0 })],
        stroke,
    );
}

pub(crate) fn paint_chevron(painter: &egui::Painter, c: Pos2, collapsed: bool, color: Color32) {
    let stroke = egui::Stroke::new(1.4, color);
    if collapsed {
        painter.line_segment([c + vec2(-3.0, -4.0), c + vec2(3.0, 0.0)], stroke);
        painter.line_segment([c + vec2(3.0, 0.0), c + vec2(-3.0, 4.0)], stroke);
    } else {
        painter.line_segment([c + vec2(-4.0, -2.0), c + vec2(0.0, 3.0)], stroke);
        painter.line_segment([c + vec2(0.0, 3.0), c + vec2(4.0, -2.0)], stroke);
    }
}

fn paint_drop_line(painter: &egui::Painter, row: Rect, top: bool, color: Color32) {
    let y = if top { row.top() } else { row.bottom() };
    let line = Rect::from_center_size(
        pos2(row.center().x, y),
        vec2((row.width() - 16.0).max(8.0), 2.0),
    );
    painter.rect_filled(line, CornerRadius::same(1), color);
}

fn sidebar_dots(ui: &mut egui::Ui, row: &Rect, id: egui::Id) -> egui::Response {
    let dots_rect =
        Rect::from_center_size(pos2(row.right() - 15.0, row.center().y), vec2(24.0, 24.0));
    ui.interact(dots_rect, id, Sense::click())
}

fn trash_menu(ui: &mut egui::Ui, action: &mut Option<TrashChoice>) {
    if ui.add(egui::Button::new("Restore")).clicked() {
        *action = Some(TrashChoice::Restore);
    }
    if ui.add(egui::Button::new("Delete forever")).clicked() {
        *action = Some(TrashChoice::Forever);
    }
}

fn editor_width(ui: &egui::Ui, inline: bool) -> f32 {
    let width = (ui.available_width() - SCROLLBAR_ROOM).max(theme::token::HIT);
    if inline {
        width
    } else {
        width.min(READING_WIDTH)
    }
}

fn line_at(text: &str, cursor: usize) -> usize {
    text.chars().take(cursor).filter(|c| *c == '\n').count()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_dimmed_row_and_a_partial_last_answer_cannot_be_copied() {
        use super::answer_to_copy;
        let engine = omacus_engine::Engine::new(Default::default());
        let old = "1 + 1\namount = 2\namount * 3";
        let new = "1 + 1\namount = 21\namount * 3";
        let pending = omacus_engine::realign(old, &engine.eval_document(old), new);
        assert_eq!(answer_to_copy(&pending, false, Some(0)), Some((0, "2")));
        assert_eq!(answer_to_copy(&pending, false, Some(2)), None);
        assert_eq!(answer_to_copy(&pending, false, None), None);
        let fresh = engine.eval_document(new);
        assert_eq!(answer_to_copy(&fresh[..2], false, None), None);
        assert_eq!(answer_to_copy(&fresh, true, None), Some((2, "63")));
    }

    #[test]
    fn find_page_shortcut_owns_repeats_without_reopening() {
        assert_eq!(
            shortcut_for(true, false, false, Key::F, false),
            Some(Shortcut::FindPage)
        );
        assert_eq!(shortcut_for(true, false, false, Key::F, true), None);
        assert!(owns_key(true, false, false, Key::F));
        assert!(!owns_key(false, false, false, Key::F));
        assert_eq!(shortcut_for(true, true, false, Key::F, false), None);
    }

    #[test]
    fn a_shortcut_does_not_eat_the_next_keystroke_in_the_same_frame() {
        let mut events = vec![
            press(Key::F, Modifiers::COMMAND, false),
            Event::Text("f".into()),
            release(Key::F),
            press(Key::R, Modifiers::NONE, false),
            Event::Text("r".into()),
        ];
        assert_eq!(take_chords(&mut events), vec![Shortcut::FindPage]);
        assert_eq!(
            events,
            vec![
                release(Key::F),
                press(Key::R, Modifiers::NONE, false),
                Event::Text("r".into())
            ]
        );
    }

    #[test]
    fn reopening_find_replaces_the_query_and_selects_the_requested_match() {
        use eframe::egui;
        let ctx = egui::Context::default();
        let mut find = crate::page_find::PageFind {
            open: true,
            focus: true,
            query: "bus".into(),
            ..Default::default()
        };
        let frame = |find: &mut crate::page_find::PageFind, events| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                let space = Rect::from_min_size(ui.next_widget_position(), vec2(680.0, BAR_ROW));
                super::show_page_find(
                    ui,
                    &super::Theme::light(),
                    find,
                    "trip",
                    "🍎 Rail\nRail\nRail",
                    space,
                );
            })
            .textures_delta
            .clear();
        };
        frame(&mut find, vec![]);
        frame(&mut find, vec![Event::Text("rail".into())]);
        assert_eq!(find.query, "rail");
        assert_eq!(find.ranges, vec![2..6, 7..11, 12..16]);
        frame(
            &mut find,
            vec![
                press(Key::Enter, Modifiers::SHIFT, false),
                release(Key::Enter),
            ],
        );
        assert_eq!(find.index, 2);
        frame(&mut find, vec![press(Key::Enter, Modifiers::NONE, false)]);
        assert_eq!(find.index, 0);
        frame(
            &mut find,
            vec![press(Key::Enter, Modifiers::COMMAND, false)],
        );
        assert_eq!(find.selection, Some(2..6));
        assert!(!find.open);
    }

    #[cfg(target_os = "linux")]
    mod editor_reveal;

    #[test]
    fn find_actions_stay_on_whole_rows_in_a_narrow_window() {
        use eframe::egui;
        let ctx = egui::Context::default();
        let mut find = crate::page_find::PageFind {
            open: true,
            query: "room".into(),
            ..Default::default()
        };
        ctx.run_ui(Default::default(), |ui| {
            let width = 420.0 - crate::sheets::SIDEBAR_WIDTH - 2.0 * super::theme::token::SPACE_5;
            ui.set_width(width);
            let space = Rect::from_min_size(ui.next_widget_position(), vec2(width, BAR_ROW));
            super::show_page_find(ui, &super::Theme::dark(), &mut find, "trip", "Room", space);
            assert!(ui.min_rect().width() <= width);
            assert!(ui.min_rect().height() < 4.0 * super::theme::token::HIT);
        })
        .textures_delta
        .clear();
    }

    #[test]
    fn hovering_never_reuses_a_reply_after_the_page_changes() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut hover = super::HoverCache {
            cursor: Some(3),
            hit: None,
            pending: Some(rx),
        };
        assert!(!hover.needs_lookup(9));
        hover.invalidate();
        tx.send(Some(super::engine::Hover {
            start: 1,
            end: 5,
            value: "42".into(),
            source_title: None,
            source_handle: None,
            used_by: 0,
        }))
        .unwrap();
        assert!(hover.needs_lookup(3));
        assert!(hover.hit.is_none());
        assert!(hover.pending.is_none());
    }

    #[test]
    fn reset_clears_the_library_and_settings_without_touching_exports() {
        let root = std::env::temp_dir().join(format!("omacus-reset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let settings = root.join("settings.toml");
        std::fs::create_dir_all(root.join("pages")).unwrap();
        std::fs::create_dir_all(root.join("trash")).unwrap();
        std::fs::create_dir_all(root.join("sync")).unwrap();
        for file in [
            "pages/trip.txt",
            "trash/old.txt",
            "sync/book.json",
            "library.automerge",
            "state.json",
            "sync-backup.zip",
            "settings.toml",
            "Trip Budget.pdf",
            "theme.toml",
        ] {
            std::fs::write(root.join(file), "test").unwrap();
        }
        for _ in 0..2 {
            super::reset_local_files(Some(&root), Some(&settings)).unwrap();
        }
        let mut kept: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        kept.sort();
        assert_eq!(kept, ["Trip Budget.pdf", "theme.toml"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    use super::find_sheets;
    use super::{
        BAR_ROW, HINT_IDLE, NameFieldKey, PopState, SIDEBAR_ROW, Shortcut, ShownPop, SwitcherEdit,
        apply_switcher_query, empty_sheet_hint, hover_from_line, hover_tip_rect, icon_slot,
        line_at, move_folder_command, name_hint_visible, new_folder_command, owns_key,
        rename_command, settings_command, sheet_event_filter, shortcut_for, shown_pop,
        sidebar_accent, sidebar_label_job, switcher_takes_focus, take_chords, take_name_field_key,
        take_switcher_edits,
    };
    use super::{SideKind, vault_row_indexes};
    use eframe::egui::{Color32, Event, FontId, ImeEvent, Key, Modifiers, Rect, pos2, vec2};
    use std::time::Duration;

    #[test]
    fn finds_sheets_by_name_then_contents() {
        let titles = [
            "Kyoto in autumn",
            "Invoice — October",
            "Kitchen",
            "Monthly budget",
        ]
        .map(String::from);
        let texts = [
            "# Kyoto\nRyokan",
            "# Invoice\nrate",
            "# Kitchen\n2 cups",
            "# Budget\nRent",
        ];
        assert_eq!(find_sheets(&titles, &texts, "ki"), vec![2, 0]);
        assert_eq!(find_sheets(&titles, &texts, "oct"), vec![1]);
        assert_eq!(find_sheets(&titles, &texts, "mb"), vec![3]);
        assert_eq!(find_sheets(&titles, &texts, "ryokan"), vec![0]);
        assert_eq!(find_sheets(&titles, &texts, ""), vec![0, 1, 2, 3]);
        assert!(find_sheets(&titles, &texts, "zzz").is_empty());
    }

    fn press(key: Key, modifiers: Modifiers, repeat: bool) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers,
        }
    }

    fn release(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[cfg(target_os = "linux")]
    mod page_switch;

    #[cfg(target_os = "linux")]
    #[test]
    fn digits_under_the_linux_launch_chord_are_text_until_ctrl_is_released() {
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        let chord = ctrl | Modifiers::ALT;
        let mut launch = super::LaunchChord::Inactive;
        launch.filter(
            &mut [Event::WindowFocused(true), Event::ModifiersChanged(chord)],
            true,
        );
        let mut events = [
            press(Key::Num1, chord, false),
            release(Key::AltLeft),
            Event::ModifiersChanged(ctrl),
            press(Key::Num7, ctrl, false),
            Event::ModifiersChanged(Modifiers::NONE),
            press(Key::ControlLeft, Modifiers::NONE, false),
            Event::ModifiersChanged(ctrl),
            press(Key::Num3, ctrl, false),
        ];
        launch.filter(&mut events, true);
        assert_eq!(events[0], Event::Text("1".into()));
        assert_eq!(events[3], Event::Text("7".into()));
        assert_eq!(events[7], press(Key::Num3, ctrl, false));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn fresh_shortcuts_and_other_fields_do_not_get_launch_digits() {
        let chord = Modifiers::CTRL | Modifiers::COMMAND | Modifiers::ALT;
        let mut launch = super::LaunchChord::Inactive;
        let mut fresh = [
            Event::WindowFocused(true),
            press(Key::ControlLeft, Modifiers::NONE, false),
            Event::ModifiersChanged(chord),
            press(Key::Num1, chord, false),
        ];
        launch.filter(&mut fresh, true);
        assert_eq!(fresh[3], press(Key::Num1, chord, false));

        let mut field = [
            Event::WindowFocused(true),
            Event::ModifiersChanged(chord),
            press(Key::Num1, chord, false),
        ];
        launch.filter(&mut field, false);
        assert_eq!(field[2], press(Key::Num1, chord, false));
    }

    #[test]
    fn switcher_moves_to_ctrl_j_and_ignores_repeats() {
        assert_eq!(
            shortcut_for(true, false, false, Key::J, false),
            Some(Shortcut::ToggleSwitcher)
        );
        assert_eq!(shortcut_for(true, false, false, Key::J, true), None);
        assert!(owns_key(true, false, false, Key::J));
        assert_eq!(
            shortcut_for(true, false, false, Key::P, false),
            Some(Shortcut::Preview)
        );
        assert!(owns_key(true, false, false, Key::P));
        assert_eq!(shortcut_for(true, false, false, Key::P, true), None);
        assert!(!owns_key(false, false, false, Key::P));
        assert_eq!(
            shortcut_for(true, true, false, Key::ArrowDown, true),
            Some(Shortcut::NextSheet)
        );
        assert_eq!(
            shortcut_for(true, true, false, Key::ArrowUp, false),
            Some(Shortcut::PrevSheet)
        );
        // Alt+Up still moves a sheet; it is not the previous-sheet chord.
        assert_eq!(shortcut_for(false, true, false, Key::ArrowUp, false), None);
        assert_eq!(
            shortcut_for(false, false, false, Key::Escape, false),
            Some(Shortcut::Dismiss)
        );
        assert_eq!(shortcut_for(false, false, false, Key::Escape, true), None);
        assert_eq!(
            shortcut_for(true, false, false, Key::Q, false),
            Some(Shortcut::Quit)
        );
        assert_eq!(shortcut_for(true, false, false, Key::W, true), None);

        let mut held = vec![
            press(Key::J, Modifiers::COMMAND, true),
            Event::Text("j".into()),
        ];
        assert!(take_chords(&mut held).is_empty());
        assert!(held.is_empty());

        let mut once = vec![
            press(Key::J, Modifiers::COMMAND, false),
            Event::Text("j".into()),
        ];
        assert_eq!(take_chords(&mut once), vec![Shortcut::ToggleSwitcher]);
        assert!(once.is_empty());

        let mut preview = vec![
            press(Key::P, Modifiers::COMMAND, false),
            Event::Text("p".into()),
        ];
        assert_eq!(take_chords(&mut preview), vec![Shortcut::Preview]);
        assert!(preview.is_empty());
    }

    #[test]
    fn settings_and_the_answers_column_have_shortcuts() {
        assert_eq!(
            shortcut_for(true, false, false, Key::Comma, false),
            Some(Shortcut::Settings)
        );
        // A held comma must not insert a comma, and a repeat must not reopen settings.
        assert_eq!(shortcut_for(true, false, false, Key::Comma, true), None);
        assert!(owns_key(true, false, false, Key::Comma));
        assert!(!owns_key(false, false, false, Key::Comma));
        assert_eq!(
            shortcut_for(true, false, false, Key::Backslash, false),
            Some(Shortcut::ToggleAnswers)
        );
        assert_eq!(shortcut_for(true, false, false, Key::Backslash, true), None);
        assert!(owns_key(true, false, false, Key::Backslash));
        // A plain backslash is still a character.
        assert!(!owns_key(false, false, false, Key::Backslash));

        let mut settings = vec![
            press(Key::Comma, Modifiers::COMMAND, false),
            Event::Text(",".into()),
        ];
        assert_eq!(take_chords(&mut settings), vec![Shortcut::Settings]);
        assert!(settings.is_empty());

        let mut answers = vec![
            press(Key::Backslash, Modifiers::COMMAND, false),
            Event::Text("\\".into()),
        ];
        assert_eq!(take_chords(&mut answers), vec![Shortcut::ToggleAnswers]);
        assert!(answers.is_empty());
    }

    #[test]
    fn switcher_types_from_text_events_and_drops_the_release() {
        assert!(!switcher_takes_focus());
        let mut events = vec![
            Event::Text("j".into()),
            press(Key::J, Modifiers::NONE, false),
            press(Key::J, Modifiers::NONE, true),
            Event::Text("j".into()),
            release(Key::J),
            Event::PointerMoved(eframe::egui::pos2(1.0, 2.0)),
        ];
        let edits = take_switcher_edits(&mut events);
        assert_eq!(
            edits,
            vec![
                SwitcherEdit::Type("j".into()),
                SwitcherEdit::Type("j".into()),
            ]
        );
        assert_eq!(events.len(), 1, "pointer events stay; keys do not");
        let mut query = String::new();
        let mut selected = 4;
        for edit in &edits {
            apply_switcher_query(&mut query, &mut selected, edit);
        }
        assert_eq!(query, "jj");
        assert_eq!(selected, 0);
    }

    #[test]
    fn switcher_backspace_ignores_the_key_release() {
        let mut events = vec![
            press(Key::Backspace, Modifiers::NONE, false),
            release(Key::Backspace),
            press(Key::Backspace, Modifiers::NONE, true),
        ];
        let edits = take_switcher_edits(&mut events);
        assert!(events.is_empty());
        assert_eq!(
            edits,
            vec![SwitcherEdit::Backspace, SwitcherEdit::Backspace]
        );
        let mut query = "caf\u{e9}".to_string();
        let mut selected = 2;
        for edit in &edits {
            apply_switcher_query(&mut query, &mut selected, edit);
        }
        assert_eq!(query, "ca");
        assert_eq!(selected, 0);

        let mut arrows = vec![
            press(Key::ArrowDown, Modifiers::NONE, true),
            release(Key::ArrowDown),
            press(Key::ArrowUp, Modifiers::NONE, false),
            release(Key::ArrowUp),
            press(Key::Enter, Modifiers::NONE, false),
            release(Key::Enter),
            press(Key::Escape, Modifiers::NONE, false),
            release(Key::Escape),
        ];
        assert_eq!(
            take_switcher_edits(&mut arrows),
            vec![
                SwitcherEdit::Down,
                SwitcherEdit::Up,
                SwitcherEdit::Confirm,
                SwitcherEdit::Close,
            ]
        );
        assert!(arrows.is_empty());
    }

    #[test]
    fn switcher_does_not_type_a_character_twice_from_ime() {
        let mut both = vec![
            Event::Text("a".into()),
            Event::Ime(ImeEvent::Commit("a".into())),
            Event::Ime(ImeEvent::Preedit {
                text: String::new(),
                active_range_chars: None,
            }),
        ];
        assert_eq!(
            take_switcher_edits(&mut both),
            vec![SwitcherEdit::Type("a".into())]
        );
        assert!(both.is_empty());

        let mut composed = vec![Event::Ime(ImeEvent::Commit("\u{3042}".into()))];
        assert_eq!(
            take_switcher_edits(&mut composed),
            vec![SwitcherEdit::Type("\u{3042}".into())]
        );
    }

    #[test]
    fn sheet_keeps_escape_while_the_switcher_is_open() {
        let open = sheet_event_filter(true);
        let closed = sheet_event_filter(false);
        let escape = press(Key::Escape, Modifiers::NONE, false);
        assert!(open.matches(&escape));
        assert!(open.matches(&press(Key::ArrowUp, Modifiers::NONE, false)));
        assert!(open.matches(&press(Key::ArrowDown, Modifiers::NONE, false)));
        assert!(open.matches(&press(Key::ArrowLeft, Modifiers::NONE, false)));
        assert!(open.matches(&press(Key::Tab, Modifiers::NONE, false)));
        assert!(!closed.matches(&escape));
        assert!(closed.matches(&press(Key::ArrowDown, Modifiers::NONE, true)));
        assert!(closed.tab && closed.horizontal_arrows && closed.vertical_arrows);
    }

    #[test]
    fn name_hints_wait_out_typing_on_that_line() {
        assert!(!name_hint_visible(true, Duration::from_millis(100)));
        assert!(name_hint_visible(true, HINT_IDLE));
        assert!(name_hint_visible(false, Duration::ZERO));
    }

    #[test]
    fn a_hover_tip_is_as_wide_as_its_value_and_stays_in_the_window() {
        let bounds = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 300.0));
        let text = vec2(148.0, 16.0);
        let token = Rect::from_min_size(pos2(100.0, 200.0), vec2(40.0, 16.0));
        let tip = hover_tip_rect(token, text, bounds);
        assert!((tip.width() - (text.x + 24.0)).abs() < 0.1);
        assert!(
            tip.width() > tip.height() * 2.0,
            "a value must not stack into a tall box"
        );
        assert!(tip.bottom() <= token.top());
        assert!(tip.left() >= bounds.left() && tip.right() <= bounds.right());
        assert!(tip.top() >= bounds.top());

        let token = Rect::from_min_size(pos2(340.0, 200.0), vec2(30.0, 16.0));
        let tip = hover_tip_rect(token, text, bounds);
        assert!((tip.width() - (text.x + 24.0)).abs() < 0.1);
        assert!(tip.right() <= bounds.right() + 0.1);
        assert!(tip.left() >= bounds.left());

        let token = Rect::from_min_size(pos2(20.0, 4.0), vec2(30.0, 16.0));
        let tip = hover_tip_rect(token, text, bounds);
        assert!(tip.top() >= token.bottom());
        assert!(tip.bottom() <= bounds.bottom());
        assert!((tip.width() - (text.x + 24.0)).abs() < 0.1);

        // A cross-page card is one rectangle: the value and "from Trip Budget"
        // share it, and it still sits above the reference when there is room.
        assert_eq!(hover_from_line("Trip Budget"), "from Trip Budget");
        let value = vec2(36.0, 16.0);
        let from = vec2(108.0, 14.0);
        let card = vec2(value.x.max(from.x), value.y + 2.0 + from.y);
        let token = Rect::from_min_size(pos2(80.0, 180.0), vec2(70.0, 18.0));
        let tip = hover_tip_rect(token, card, bounds);
        assert!(
            tip.bottom() <= token.top(),
            "the card overlaps the reference"
        );
        assert!(tip.width() + 0.1 >= card.x + 24.0);
        assert!(tip.height() > value.y + 16.0);
    }

    #[test]
    fn turn_on_sync_explains_the_idea_before_setup() {
        let text = crate::sync::intro_lines().join(" ");
        assert!(text.contains("cannot read them"));
        assert!(text.contains("12 recovery words"));
        assert!(text.contains("link another phone"));
        assert!(text.contains("stay as files on this computer"));
        assert!(text.contains("encrypted on this computer"));
        assert!(!text.to_lowercase().contains("paused"));
        assert!(!text.contains("coming soon"));
        assert!(!text.contains("continues in the web app"));
    }

    #[test]
    fn settings_is_a_switcher_command() {
        assert!(!settings_command(""));
        assert!(!settings_command("s"));
        assert!(!settings_command("  s "));
        assert!(settings_command("se"));
        assert!(settings_command("Set"));
        assert!(settings_command("settings"));
        assert!(!settings_command("settingx"));
        assert!(!settings_command("page"));
        assert!(!new_folder_command(""));
        assert!(!new_folder_command("f"));
        assert!(new_folder_command("ne"));
        assert!(new_folder_command("folder"));
        assert!(!new_folder_command("folders"));
        assert!(!move_folder_command("m"));
        assert!(!rename_command(""));
        assert!(!rename_command("r"));
        assert!(rename_command("re"));
        assert!(rename_command("Rename"));
        assert!(rename_command("rename variable"));
        assert!(!rename_command("renamed"));
        assert!(move_folder_command("mo"));
        assert!(move_folder_command("move to"));
        assert!(!move_folder_command("movie"));
    }

    #[test]
    fn sidebar_buttons_line_up_with_the_rows_dots() {
        let row = Rect::from_min_size(pos2(10.0, 8.0), vec2(190.0, BAR_ROW));
        let sheet = Rect::from_min_size(pos2(10.0, 40.0), vec2(190.0, SIDEBAR_ROW));
        let dots = Rect::from_center_size(
            pos2(sheet.right() - 15.0, sheet.center().y),
            vec2(24.0, 24.0),
        );
        assert_eq!(icon_slot(row, 0).center().x, dots.center().x);
        assert_eq!(icon_slot(row, 0).center().y, row.center().y);
        assert!(icon_slot(row, 1).right() < icon_slot(row, 0).left());
        // Level with ⋯ above the sheet (8 down, 28 tall, in both panels).
        assert_eq!(row.center().y, 8.0 + 28.0 / 2.0);
    }

    #[test]
    fn empty_sheet_mentions_the_sidebar() {
        assert!(empty_sheet_hint(true).contains("Ctrl+B"));
        assert!(empty_sheet_hint(true).contains("Ctrl+J"));
        assert!(empty_sheet_hint(false).contains("strip on the left"));
        assert!(!empty_sheet_hint(false).to_lowercase().contains("sheet"));
        assert!(!empty_sheet_hint(true).to_lowercase().contains("sheet"));
        assert_eq!(line_at("a\nb\nc", 0), 0);
        assert_eq!(line_at("a\nb\nc", 2), 1);
    }

    #[test]
    fn a_long_sheet_name_stays_on_one_row() {
        let row = Rect::from_min_size(pos2(8.0, 40.0), vec2(180.0, SIDEBAR_ROW));
        let bar = sidebar_accent(row);
        assert!((bar.center().y - row.center().y).abs() < 0.01);
        assert!((bar.height() - 16.0).abs() < 0.01);
        assert!(bar.top() >= row.top() && bar.bottom() <= row.bottom());
        let job = sidebar_label_job(
            "Weekend Plans",
            FontId::proportional(14.0),
            Color32::WHITE,
            80.0,
        );
        assert_eq!(job.wrap.max_rows, 1);
        assert!(job.wrap.break_anywhere);
        assert_eq!(job.wrap.overflow_character, Some('\u{2026}'));
        assert_eq!(job.text, "Weekend Plans");
    }

    fn idle_pop(value: bool) -> PopState {
        PopState {
            naming: false,
            menu: false,
            prompt: false,
            completion: false,
            value,
            typing: false,
            dialog: false,
        }
    }

    #[test]
    fn only_one_popup_is_visible() {
        let value = idle_pop(true);
        assert_eq!(shown_pop(value), ShownPop::Value);
        assert_eq!(
            shown_pop(PopState {
                typing: true,
                ..value
            }),
            ShownPop::None
        );
        assert_eq!(
            shown_pop(PopState {
                completion: true,
                ..value
            }),
            ShownPop::Completion
        );
        assert_eq!(
            shown_pop(PopState {
                completion: true,
                typing: true,
                ..value
            }),
            ShownPop::Completion
        );
        assert_eq!(
            shown_pop(PopState {
                prompt: true,
                completion: true,
                ..value
            }),
            ShownPop::Prompt
        );
        assert_eq!(
            shown_pop(PopState {
                menu: true,
                prompt: true,
                completion: true,
                ..value
            }),
            ShownPop::Menu
        );
        assert_eq!(
            shown_pop(PopState {
                naming: true,
                menu: true,
                value: true,
                ..value
            }),
            ShownPop::Rename
        );
        assert_eq!(
            shown_pop(PopState {
                dialog: true,
                naming: true,
                value: true,
                ..value
            }),
            ShownPop::None
        );
        assert_eq!(shown_pop(idle_pop(false)), ShownPop::None);
    }

    #[test]
    fn a_name_field_keeps_editing_keys() {
        let editing = vec![
            Event::Text("2".into()),
            Event::Text(" ".into()),
            Event::Text(".".into()),
            Event::Paste("Trip Budget".into()),
            press(Key::A, Modifiers::COMMAND, false),
            press(Key::ArrowLeft, Modifiers::SHIFT, false),
            press(Key::ArrowRight, Modifiers::NONE, false),
            press(Key::Home, Modifiers::NONE, false),
            press(Key::End, Modifiers::NONE, false),
            press(Key::Delete, Modifiers::NONE, false),
            press(Key::Backspace, Modifiers::COMMAND, false),
            Event::Copy,
            Event::Cut,
        ];
        let mut kept = editing.clone();
        assert_eq!(take_name_field_key(&mut kept), None);
        assert_eq!(kept.len(), editing.len());

        // The folder dialog used to feed every key through the switcher, which
        // appends text and drops selection, copy, and cut.
        let mut stolen = editing.clone();
        let edits = take_switcher_edits(&mut stolen);
        assert!(
            stolen.is_empty(),
            "the switcher path removes editing events"
        );
        assert!(
            edits
                .iter()
                .any(|edit| matches!(edit, SwitcherEdit::Type(text) if text == "2"))
        );
        assert!(
            edits
                .iter()
                .any(|edit| matches!(edit, SwitcherEdit::Type(text) if text == " "))
        );
        assert!(
            edits
                .iter()
                .any(|edit| matches!(edit, SwitcherEdit::Type(text) if text == "Trip Budget"))
        );
        assert_eq!(edits.len(), 4, "only the four text inserts survive");

        let mut enter = vec![
            press(Key::Enter, Modifiers::NONE, false),
            Event::Text("a".into()),
        ];
        assert_eq!(take_name_field_key(&mut enter), Some(NameFieldKey::Confirm));
        assert!(matches!(enter.as_slice(), [Event::Text(text)] if text == "a"));

        let mut esc = vec![press(Key::Escape, Modifiers::NONE, false)];
        assert_eq!(take_name_field_key(&mut esc), Some(NameFieldKey::Cancel));
        assert!(esc.is_empty());
    }
    #[test]
    fn a_collapsed_folder_stays_under_my_pages() {
        use crate::sheets::SideEntry;
        let folder = |id: &str, depth, collapsed| SideEntry {
            depth,
            kind: SideKind::Folder {
                id: id.into(),
                name: id.into(),
                collapsed,
            },
        };
        let page = |id: &str, depth| SideEntry {
            depth,
            kind: SideKind::Page { id: id.into() },
        };
        let inside = |folder: &str| -> Vec<String> {
            match folder {
                "pantry" => vec!["oats".into(), "bread".into()],
                "local" => vec!["draft".into()],
                _ => Vec::new(),
            }
        };
        let synced = |id: &str| id != "draft";

        // Open: the folder and its pages are rows.
        let open = [
            page("ferry", 0),
            folder("pantry", 0, false),
            page("oats", 1),
            page("bread", 1),
        ];
        assert_eq!(vault_row_indexes(&open, synced, inside).len(), 4);

        // Collapsed: its pages are not rows, and the folder is still there.
        let shut = [
            page("ferry", 0),
            folder("pantry", 0, true),
            folder("local", 0, true),
            folder("empty", 0, false),
        ];
        let rows = vault_row_indexes(&shut, synced, inside);
        assert!(rows.contains(&1), "a collapsed folder left the sidebar");
        assert!(!rows.contains(&2), "a folder of unsynced pages was listed");
        assert!(rows.contains(&3), "an empty folder left the sidebar");
    }
}
