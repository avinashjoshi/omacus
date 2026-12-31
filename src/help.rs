//! The help overlay: keyboard shortcuts, syntax by example, tips, and About
//! (version, updates and links).

use eframe::egui::{self, CornerRadius, FontId, Frame, Margin, RichText, Sense, vec2};

use crate::design;
use crate::settings::{self, Settings};
use crate::theme::{Theme, token::*};
use crate::update::{self, Check, Method, Notes, Offer, State, Updates};
use omacus_engine::Engine;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Keyboard,
    Syntax,
    Tips,
    About,
    Settings,
    Appearance,
    Sync,
    Privacy,
    Data,
    Updates,
}

impl Tab {
    pub fn from_name(name: &str) -> Self {
        match name {
            "syntax" => Tab::Syntax,
            "tips" => Tab::Tips,
            "about" => Tab::About,
            "settings" => Tab::Settings,
            "appearance" => Tab::Appearance,
            "sync" => Tab::Sync,
            "privacy" => Tab::Privacy,
            "data" => Tab::Data,
            "update" | "updates" => Tab::Updates,
            _ => Tab::Keyboard,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Tab::Keyboard => "Keyboard shortcuts",
            Tab::Syntax => "Syntax",
            Tab::Tips => "Tips & tricks",
            Tab::About => "Help & About",
            Tab::Settings => "Settings",
            Tab::Appearance => "Appearance & editing",
            Tab::Sync => "Sync",
            Tab::Privacy => "Privacy",
            Tab::Data => "Data & backups",
            Tab::Updates => "Updates",
        }
    }

    fn section(self) -> Self {
        match self {
            Self::Keyboard | Self::Syntax | Self::Tips => Self::About,
            _ => self,
        }
    }

    pub fn back(self, compact: bool) -> Option<Self> {
        if self != self.section() {
            Some(Self::About)
        } else if compact && self != Self::Settings {
            Some(Self::Settings)
        } else {
            None
        }
    }
}

fn rail() -> &'static [Tab] {
    &[
        Tab::Appearance,
        Tab::Sync,
        Tab::Privacy,
        Tab::Data,
        Tab::Updates,
        Tab::About,
    ]
}

pub enum Action {
    Close,
    SyncBack,
    /// Open the syntax examples as a new sheet to play with.
    OpenExamples,
    Later(String),
    Restart,
    /// A choice on the Settings tab moved.
    SettingsChanged,
    /// Save every page, folder, and setting.
    ExportEverything,
    RestoreBackup,
    AskReset,
    /// Unlock a page the sync card named. The id is this computer's page id.
    Unlock(String),
}

const KEYS: &[(&str, &[(&str, &str)])] = &[
    (
        "Pages",
        &[
            ("Ctrl+N", "New page"),
            ("Ctrl+F", "Find in the current page"),
            ("Ctrl+J", "Go to a page by name"),
            ("Ctrl+Alt+↑  /  Ctrl+Alt+↓", "Previous / next page"),
            ("Ctrl+Tab  /  Ctrl+Shift+Tab", "Next / previous page"),
            ("Ctrl+PgDn  /  Ctrl+PgUp", "Next / previous page"),
            ("Ctrl+1 … Ctrl+9", "Jump to a page"),
            ("Alt+↑  /  Alt+↓", "Move the page up / down"),
            (
                "Ctrl+Shift+Delete",
                "Delete the page (asks first; kept in Recently deleted)",
            ),
            ("Ctrl+B", "Expand / collapse the sidebar"),
            (
                "Drag",
                "Reorder a page or folder, or drop a page onto a folder",
            ),
            (
                "Lock…",
                "Password-lock a page or folder. A forgotten password can't be recovered",
            ),
        ],
    ),
    (
        "Results",
        &[
            ("Click a result", "Copy it, with a short confirmation"),
            ("Hover a name or number", "See its value"),
            ("Ctrl+\\", "Switch answers between Column and Inline"),
            ("Ctrl+Shift+C", "Copy the last result"),
            ("Ctrl+Shift+S", "Copy the page with its answers"),
            ("Ctrl+Shift+M", "Copy the page as a Markdown table"),
            ("Ctrl+Shift+L", "Copy a share link to the page"),
            (
                "Ctrl+P",
                "Preview the page. Print and Export PDF use that view",
            ),
        ],
    ),
    (
        "Autocomplete",
        &[
            ("Tab", "Accept the suggestion"),
            ("Ctrl+Space", "Open suggestions. Enter then accepts"),
            ("↑  /  ↓", "Choose a suggestion"),
            ("Esc", "Dismiss suggestions"),
            (
                "Enter",
                "A new line, unless suggestions were opened with Ctrl+Space",
            ),
        ],
    ),
    (
        "Editing",
        &[
            ("Ctrl+Z  /  Ctrl+Shift+Z", "Undo / redo (per page)"),
            (
                "F2",
                "Rename a variable, everywhere on the page. Enter applies, Esc cancels",
            ),
            ("Ctrl+A", "Select all"),
            ("Ctrl+Plus  /  Ctrl+Minus", "Zoom in / out"),
            ("Ctrl+0", "Reset zoom"),
        ],
    ),
    (
        "Window",
        &[
            ("F1  /  Ctrl+/", "This help"),
            (
                "Ctrl+,",
                "Settings: theme, answers column, export folder, update checks",
            ),
            ("Esc", "Close the switcher, preview, help, or a dialog"),
            ("Ctrl+W  /  Ctrl+Q", "Quit (everything is saved)"),
            ("Super+Ctrl+Alt+=", "Open Omacus from anywhere (Omarchy)"),
        ],
    ),
];

/// Each group is evaluated as its own little sheet, so variables carry over.
const SYNTAX: &[(&str, &[&str])] = &[
    (
        "Arithmetic",
        &[
            "2^10",
            "sqrt(144) + 10 mod 3",
            "5 x 3",
            "1.5k * 4",
            "2.5 lakh / 12",
            "10 times 3 plus 2",
        ],
    ),
    (
        "Percentages",
        &[
            "20% of 340",
            "5% on $200",
            "15% off $1,299",
            "$120 as % of $480",
            "5% of what is 6",
            "18% tip on $62",
            "10% off 20% off $100",
            "$84 split 3 ways",
        ],
    ),
    (
        "Units",
        &[
            "3.5 km in miles",
            "2 hours + 45 min in minutes",
            "72 fahrenheit in celsius",
            "10 GB / 4",
            "4 GB at 100 Mbps",
            "60 mph in km/h",
            "2 imperial pints in ml",
        ],
    ),
    (
        "Currency",
        &[
            "$30 in EUR",
            "€50 + £20 in USD",
            "£250 in USD",
            "$100 in JPY",
            "C$100 in USD",
            "€12,50 * 2",
        ],
    ),
    (
        "Variables",
        &[
            "rent = $1,450",
            "rent * 12",
            "rate = $85/hour",
            "rate * 30 hours",
        ],
    ),
    (
        "Totals",
        &[
            "Coffee $4.50",
            "Lunch with Sam $18",
            "Taxi $12",
            "total",
            "average",
            "prev * 2",
            "sum(10, 20, 30)",
            "max($5, $12)",
        ],
    ),
    (
        "Time zones",
        &[
            "6pm PST in Tokyo",
            "3pm PST on Dec 1 in London",
            "in 90 minutes in Tokyo",
            "3pm + 45 min",
            "time in Sydney",
            "10:30 London to New York",
            "now in Berlin",
        ],
    ),
    (
        "Dates",
        &[
            "today",
            "tomorrow + 2 weeks",
            "now - 90 minutes",
            "days until Dec 25",
            "workdays in November",
            "days since Jan 1",
            "Jan 31 + 1 month",
            "Dec 25 - Dec 1",
            "next Friday",
        ],
    ),
    (
        "Number bases",
        &["255 in hex", "0xff in decimal", "10 in binary"],
    ),
    (
        "Design",
        &[
            "16px in rem",
            "12pt in px",
            "#ff8800 in rgb", // design-allow: a colour the calculator converts, not a UI token
            "rgb(51, 102, 153) in hex",
            "hsl(210, 50%, 40%)",
        ],
    ),
    (
        "Notes",
        &[
            "# A header",
            "// a comment line",
            "Rent: $1,450",
            "\"quoted text\" 40 + 2",
            "- hotel = 3 nights * $180",
            "hotel * 2",
            "rent = $100 # monthly",
        ],
    ),
];

const TIPS: &[(&str, &str)] = &[
    (
        "Write like notes",
        "Words Omacus doesn't know are ignored, so `Lunch with Sam $18` just works. A markdown prefix comes off first: `- hotel = 3 nights * $180` sets hotel. `#` at the start of a line is a heading; `#` later on the line is a comment (`rent = $100 # monthly`), drawn in the comment colour. Put labels before a colon (`Rent: $1,450`) to keep them out of the math entirely.",
    ),
    (
        "Blocks and totals",
        "`sum`, `total` and `average` cover the lines above, back to the last blank line or prose heading, and work in a calculation too (`total * 1.08`). A list, a quote or a task stays in the block. `sum(1, 2, 3)`, `avg(2, 4)`, `min` and `max` take arguments. Leave a blank line to start a new block.",
    ),
    (
        "Chain with prev",
        "`prev` is the result of the line above: `prev * 2`, `prev in EUR`.",
    ),
    (
        "Name things",
        "`rent = $1,450` defines a variable for the rest of the page. The name where you define it is one colour, a later use is another, and keywords and units have a third. Hover a name or a number (`1.5k`) to see its value. F2 or the right-click menu renames that name everywhere on the page, including `@handle.name` on other pages. On a phone, long-press the name or tap Rename. A name from another page is `@handle.name`, for example `@trip.total`. Typing `@` lists pages. Autocomplete offers names as you type, with a short description.",
    ),
    (
        "One page per thing",
        "Make a page per trip, budget or project with Ctrl+N. The first line is the title, so start with `# Kyoto trip`.",
    ),
    (
        "Nothing to save",
        "Pages save as you type and reopen with your cursor where you left it. Quit with Ctrl+Q or Ctrl+W. Esc only closes the switcher, the preview, help, or a dialog.",
    ),
    (
        "Preview and print",
        "`Ctrl+P` shows the page as rendered notes. Each source line stays its own line, a blank line stays blank, and a `#` or `//` comment is a quiet note on that line. With the answers column on, each answer sits in a column on the right; with it off, the answer follows the line. Print and Export PDF use that view. Esc returns to editing. Tables are drawn, and a cell is not calculated.",
    ),
    (
        "Deleted isn't gone",
        "Deleted pages go to `{data}/trash`. Pages are plain text files in `{data}/pages`, so search, sync or back them up.",
    ),
    (
        "Copy a page",
        "`Ctrl+Shift+S` copies the whole page with each answer lined up after its line, ready to paste into a message or a doc.",
    ),
    (
        "Jump between pages",
        "`Ctrl+J` and a few letters of a page's name (or something written in it), then Enter. Type `settings` to open Settings. `Ctrl+Alt+↑` and `Ctrl+Alt+↓` move to the previous or next page.",
    ),
    (
        "Copy fast",
        "Click any result to copy it, or `Ctrl+Shift+C` for the last one, then paste anywhere.",
    ),
    (
        "Share a page",
        "Share (top right, or `Ctrl+Shift+L`) copies a link that opens the page, live, in any browser at app.omacus.com. The page is inside the link; nothing is uploaded. Paste a share link into a page to open it here.",
    ),
    (
        "Time zones",
        "Abbreviations follow daylight saving: `PST` in summer means Pacific time. Cities work too: `9am Chicago in Berlin`.",
    ),
    (
        "From the terminal",
        "`omacus '$100 in EUR'` prints one answer. `cat page.txt | omacus -` evaluates a whole page.",
    ),
    (
        "Theme",
        "Open Settings with `Ctrl+,` or the gear at the bottom of the sidebar. Appearance & editing offers Light, Dark, Paper, Dusk, the Omarchy theme, or your own file at `{theme}`. Auto uses that file if it exists, then the Omarchy theme, then the system's light or dark mode. `Ctrl+\\` switches answers between Column and Inline. In Data & backups, choose where to save PDFs and whether to ask before replacing one.",
    ),
];

/// Shortcut names as the platform writes them: `Ctrl+Shift+C` is `⌘⇧C` on macOS.
pub fn keys(s: &str) -> String {
    if cfg!(target_os = "macos") {
        // ⌘Space is Spotlight. This shortcut is the Control key on every platform.
        s.replace("Ctrl+Space", "⌃Space")
            .replace("Ctrl+", "⌘")
            .replace("Shift+", "⇧")
            .replace("Alt+", "⌥")
    } else {
        s.to_string()
    }
}

pub fn examples_sheet() -> String {
    let mut s =
        String::from("# Omacus examples\n// Play around: edit anything, results update live.\n");
    for (group, lines) in SYNTAX {
        s.push_str(&format!("\n# {group}\n"));
        for line in *lines {
            s.push_str(line);
            s.push('\n');
        }
    }
    s
}

/// The app icon at two sizes, so it's crisp both at 16px and in About.
pub struct Logo {
    pub small: egui::TextureHandle,
    pub large: egui::TextureHandle,
}

const SITE: &str = "https://omacus.com";
const REPO: &str = "https://github.com/avinashjoshi/omacus";

pub fn compact(size: egui::Vec2) -> bool {
    size.x < 800.0 || size.y < 470.0
}

const RAIL: f32 = 224.0;

#[allow(clippy::too_many_arguments)]
pub fn show(
    ctx: &egui::Context,
    tab: &mut Tab,
    theme: &Theme,
    engine: &Engine,
    logo: &Logo,
    updates: &Updates,
    settings: &mut Settings,
    sync: &mut crate::sync::Session,
    store: &crate::sheets::Store,
    search: &mut Option<String>,
) -> Option<Action> {
    let available = updates.available();
    let before = settings.clone();
    let frame = Window {
        theme,
        logo,
        update: available.is_some(),
        sync_step: sync.screen as u8,
        sync_back: sync.can_go_back(),
        frozen: sync.frozen(),
    };
    let action = frame.show(ctx, tab, |ui, tab| {
        if *tab != Tab::Keyboard {
            *search = None;
        }
        match *tab {
            Tab::Settings => index(ui, theme, tab, settings, sync, available.as_ref()),
            Tab::Appearance => settings::appearance(ui, settings, theme, engine),
            Tab::Privacy => settings::privacy(ui, settings, theme),
            Tab::Data => return settings::data(ui, settings, theme),
            Tab::Updates => {
                let action = update_panel(ui, theme, logo, updates, available.as_ref());
                settings::update_checks(ui, settings, theme);
                return action;
            }
            Tab::Sync => {
                if sync.screen == crate::sync::Screen::Closed && sync.move_pending().is_none() {
                    sync.open_entry();
                }
                return crate::sync::embed(ui, theme, sync, store).map(Action::Unlock);
            }
            Tab::About => about(ui, theme, logo, tab),
            Tab::Keyboard => keyboard(ui, theme, search),
            Tab::Syntax => return syntax(ui, theme, engine).then_some(Action::OpenExamples),
            Tab::Tips => tips(ui, theme),
        }
        None
    });
    if before != *settings {
        Some(Action::SettingsChanged)
    } else {
        action
    }
}

struct Window<'a> {
    theme: &'a Theme,
    logo: &'a Logo,
    update: bool,
    sync_step: u8,
    sync_back: bool,
    frozen: bool,
}

impl Window<'_> {
    fn show(
        &self,
        ctx: &egui::Context,
        tab: &mut Tab,
        body: impl FnOnce(&mut egui::Ui, &mut Tab) -> Option<Action>,
    ) -> Option<Action> {
        let screen = ctx.content_rect();
        let small = compact(screen.size());
        let size = if small {
            screen.size() - vec2(2.0, 2.0)
        } else {
            (screen.size() - vec2(SPACE_6, SPACE_6)).min(vec2(860.0, 640.0))
        };
        if !small && *tab == Tab::Settings {
            *tab = Tab::Appearance;
        }
        let id = egui::Id::unique("omacus-help");
        let radius = if small { 0 } else { RADIUS_LG };
        let mut action = None;
        let modal = egui::Modal::new(id)
            .area(settings_area(id, screen, size))
            .frame(design::dialog_pad(self.theme, Margin::ZERO).corner_radius(radius))
            .backdrop_color(design::backdrop(self.theme))
            .show(ctx, |ui| {
                ui.set_width(size.x);
                ui.set_height(size.y);
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                ui.spacing_mut().interact_size.y = HIT;
                ui.horizontal_top(|ui| {
                    if !small {
                        sidebar(ui, self.theme, tab, self.logo, self.update);
                        let (line, _) = ui.allocate_exact_size(vec2(1.0, size.y), Sense::hover());
                        ui.painter()
                            .rect_filled(line, CornerRadius::ZERO, self.theme.border());
                    }
                    Frame::NONE
                        .fill(self.theme.background)
                        .corner_radius(CornerRadius {
                            ne: radius,
                            se: radius,
                            ..Default::default()
                        })
                        .show(ui, |ui| {
                            ui.set_width(size.x - if small { 0.0 } else { RAIL + 1.0 });
                            ui.set_height(size.y);
                            ui.vertical(|ui| {
                                if self.header(ui, tab, small) {
                                    action = Some(Action::SyncBack);
                                    return;
                                }
                                let step = (*tab == Tab::Sync).then_some(self.sync_step);
                                action = pane(ui, (*tab, step), small, |ui| body(ui, tab));
                            });
                        });
                });
                if let Some(r) = focused(ui) {
                    ui.painter().with_clip_rect(r.interact_rect).rect_stroke(
                        r.rect,
                        design::radius_row(),
                        egui::Stroke::new(1.5, self.theme.accent),
                        egui::StrokeKind::Inside,
                    );
                }
            });
        if modal.should_close() {
            action.get_or_insert(Action::Close);
        }
        action
    }

    fn header(&self, ui: &mut egui::Ui, tab: &mut Tab, small: bool) -> bool {
        let mut sync_back = false;
        let inset = if small { SPACE_2 } else { SPACE_4 };
        let pad = if small { SPACE_4 } else { SPACE_5 };
        Frame::NONE
            .inner_margin(Margin::symmetric(pad as i8, inset as i8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = SPACE_2;
                    let nested = *tab == Tab::Sync && self.sync_back;
                    if (nested || tab.back(small).is_some())
                        && ui
                            .add_enabled(
                                !self.frozen,
                                egui::Button::new(RichText::new("← Back").color(self.theme.accent))
                                    .frame(false),
                            )
                            .clicked()
                    {
                        if nested {
                            sync_back = true;
                        } else if let Some(parent) = tab.back(small) {
                            *tab = parent;
                        }
                    }
                    let title = RichText::new(tab.title())
                        .size(if small { TYPE_TITLE } else { TYPE_DISPLAY })
                        .color(self.theme.text());
                    ui.label(title);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close = egui::Button::new(
                            RichText::new("✕").size(TYPE_TITLE).color(self.theme.dim),
                        )
                        .min_size(vec2(HIT, HIT))
                        .frame(false);
                        if ui.add(close).on_hover_text("Close settings").clicked() {
                            ui.close();
                        }
                    });
                });
            });
        ui.separator();
        sync_back
    }
}

fn focused(ui: &egui::Ui) -> Option<egui::Response> {
    let id = ui.memory(|m| m.focused())?;
    ui.ctx()
        .read_response(id)
        .filter(|r| r.layer_id == ui.layer_id())
}

pub(crate) fn open_updates(ctx: &egui::Context) -> Tab {
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique("updates-top"), true));
    Tab::Updates
}

fn pane(
    ui: &mut egui::Ui,
    key: (Tab, Option<u8>),
    small: bool,
    body: impl FnOnce(&mut egui::Ui) -> Option<Action>,
) -> Option<Action> {
    let pad = if small { SPACE_4 } else { SPACE_5 };
    let mut scroll = egui::ScrollArea::vertical().id_salt(key);
    if key.0 == Tab::Updates
        && ui
            .data_mut(|data| data.remove_temp::<bool>(egui::Id::unique("updates-top")))
            .unwrap_or_default()
    {
        scroll = scroll.vertical_scroll_offset(0.0);
    }
    scroll
        .min_scrolled_height(0.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let result = Frame::NONE
                .inner_margin(Margin::same(pad as i8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing = vec2(SPACE_2, SPACE_4);
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    body(ui)
                });
            if let Some(r) = focused(ui)
                && r.gained_focus()
                && result.response.rect.contains(r.rect.center())
            {
                r.scroll_to_me(None);
            }
            result.inner
        })
        .inner
}

fn settings_area(id: egui::Id, screen: egui::Rect, size: egui::Vec2) -> egui::Area {
    // The center anchor uses the previous frame's measured content size.
    // Settings has a specified size, so scrollbars and wider rows must not
    // feed back into the panel position on the next frame.
    let inset = ((screen.size() - size - vec2(2.0, 2.0)) * 0.5).max(egui::Vec2::ZERO);
    egui::Modal::default_area(id)
        .anchor(egui::Align2::LEFT_TOP, inset)
        .constrain(false)
}

fn sidebar(ui: &mut egui::Ui, theme: &Theme, tab: &mut Tab, logo: &Logo, update: bool) {
    let height = ui.available_height();
    Frame::NONE
        .inner_margin(Margin::same(SPACE_3 as i8))
        .show(ui, |ui| {
            ui.set_width(RAIL - 2.0 * SPACE_3);
            ui.set_height(height - 2.0 * SPACE_3);
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = SPACE_1;
                ui.horizontal(|ui| {
                    ui.add_space(SPACE_3);
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(SPACE_5, HIT + SPACE_2), Sense::hover());
                    crate::app::paint_icon(
                        ui.painter(),
                        crate::app::Icon::Gear,
                        rect.center(),
                        theme.dim,
                    );
                    ui.add_space(SPACE_2);
                    ui.label(
                        RichText::new("Settings")
                            .size(TYPE_TITLE)
                            .color(theme.text()),
                    );
                });
                ui.add_space(SPACE_3);
                for &page in rail() {
                    if link_row(
                        ui,
                        theme,
                        page,
                        None,
                        tab.section() == page,
                        update && page == Tab::Updates,
                    ) {
                        *tab = page;
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = SPACE_1;
                        ui.add_space(SPACE_4);
                        ui.add(egui::Image::new((logo.small.id(), vec2(SPACE_4, SPACE_4))));
                        let label = RichText::new(format!("Omacus   v{}", update::current()))
                            .size(TYPE_BODY)
                            .color(theme.dim);
                        if ui
                            .add(
                                egui::Button::new(label)
                                    .frame(false)
                                    .min_size(vec2(0.0, HIT)),
                            )
                            .on_hover_text("About Omacus")
                            .clicked()
                        {
                            *tab = Tab::About;
                        }
                    });
                });
            });
        });
}

fn index(
    ui: &mut egui::Ui,
    theme: &Theme,
    tab: &mut Tab,
    settings: &Settings,
    sync: &crate::sync::Session,
    available: Option<&Offer>,
) {
    ui.spacing_mut().item_spacing.y = SPACE_1;
    for &page in rail() {
        let summary = match page {
            Tab::Appearance => format!(
                "{} · {}",
                settings.theme.label(),
                if settings.hide_answers {
                    "Inline answers"
                } else {
                    "Answers in a column"
                }
            ),
            Tab::Sync => sync
                .chip(std::time::Instant::now())
                .label()
                .unwrap_or("Set up or manage sync")
                .to_owned(),
            Tab::Privacy if settings.lock_minutes == 0 => "No inactivity timer".into(),
            Tab::Privacy => format!(
                "Lock again after {}",
                settings::lock_label(settings.lock_minutes)
            ),
            Tab::Data => "Export, restore, PDF folder and reset".into(),
            Tab::Updates => available.map_or_else(
                || format!("Running v{}", update::current()),
                |offer| match offer.state {
                    State::Installing => format!("Installing v{}…", offer.version),
                    State::Installed { .. } => format!("Restart to use v{}", offer.version),
                    State::Failed(_) => "Installation failed · Try again".into(),
                    State::Available => format!("Version {} available", offer.version),
                },
            ),
            Tab::About => "Keyboard shortcuts, syntax and tips".into(),
            _ => unreachable!(),
        };
        if link_row(ui, theme, page, Some(&summary), false, false) {
            *tab = page;
        }
        if page != Tab::About {
            ui.separator();
        }
    }
}

fn link_row(
    ui: &mut egui::Ui,
    theme: &Theme,
    tab: Tab,
    summary: Option<&str>,
    active: bool,
    dot: bool,
) -> bool {
    let width = ui.available_width();
    let detail = summary.map(|s| {
        ui.painter().layout(
            s.into(),
            FontId::proportional(TYPE_BODY),
            theme.dim,
            width - 2.0 * SPACE_6,
        )
    });
    let height = detail
        .as_ref()
        .map_or(HIT + SPACE_2, |g| g.size().y + HIT + SPACE_4);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, tab.title())
    });
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, design::radius_row(), theme.selection);
        painter.rect_filled(
            egui::Rect::from_center_size(rect.left_center() + vec2(1.5, 0.0), vec2(3.0, SPACE_4)),
            design::radius_row(),
            theme.accent,
        );
    } else if resp.hovered() {
        painter.rect_filled(rect, design::radius_row(), theme.hover);
    }
    let color = if active || detail.is_some() {
        theme.text()
    } else {
        theme.dim
    };
    let center = rect.left_center();
    if matches!(tab, Tab::Keyboard | Tab::Syntax | Tab::Tips) {
        crate::app::paint_chevron(
            painter,
            rect.right_center() - vec2(SPACE_4, 0.0),
            true,
            theme.dim,
        );
    } else {
        section_icon(
            painter,
            tab,
            center + vec2(if detail.is_some() { SPACE_3 } else { SPACE_5 }, 0.0),
            if active || detail.is_some() {
                theme.accent
            } else {
                theme.dim
            },
        );
    }
    let text = if let Some(galley) = detail {
        let at = rect.left_top() + vec2(SPACE_6, SPACE_3);
        let title = painter.text(
            at,
            egui::Align2::LEFT_TOP,
            tab.title(),
            FontId::proportional(TYPE_TITLE),
            color,
        );
        painter.galley(title.left_bottom() + vec2(0.0, SPACE_1), galley, theme.dim);
        crate::app::paint_chevron(
            painter,
            rect.right_center() - vec2(SPACE_3, 0.0),
            true,
            theme.dim,
        );
        title
    } else {
        let offset = if tab != tab.section() {
            SPACE_3
        } else {
            SPACE_6 + SPACE_2
        };
        painter.text(
            center + vec2(offset, 0.0),
            egui::Align2::LEFT_CENTER,
            tab.title(),
            FontId::proportional(TYPE_LABEL),
            color,
        )
    };
    if dot {
        painter.circle_filled(text.right_center() + vec2(SPACE_3, 0.0), 3.0, theme.accent);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn section_icon(p: &egui::Painter, tab: Tab, c: egui::Pos2, color: egui::Color32) {
    let stroke = egui::Stroke::new(1.5, color);
    match tab {
        Tab::Appearance => {
            p.circle_stroke(c, 7.0, stroke);
            p.line_segment([c - vec2(0.0, 7.0), c + vec2(0.0, 7.0)], stroke);
            p.line_segment([c + vec2(3.0, -4.0), c + vec2(3.0, 4.0)], stroke);
        }
        Tab::Privacy => crate::app::paint_lock(p, c, true, color),
        Tab::Sync => crate::app::paint_icon(p, crate::app::Icon::Cloud, c, color),
        Tab::Data => {
            p.rect_stroke(
                egui::Rect::from_center_size(c, vec2(14.0, 12.0)),
                1,
                stroke,
                egui::StrokeKind::Middle,
            );
            p.line_segment([c + vec2(-7.0, -2.0), c + vec2(7.0, -2.0)], stroke);
            p.line_segment([c + vec2(-3.0, 1.0), c + vec2(3.0, 1.0)], stroke);
        }
        Tab::Updates => update_icon(p, c, color),
        Tab::About => {
            p.circle_stroke(c, 7.0, stroke);
            p.text(
                c,
                egui::Align2::CENTER_CENTER,
                "?",
                FontId::proportional(TYPE_CAPTION),
                color,
            );
        }
        _ => {}
    }
}

pub(crate) fn update_icon(p: &egui::Painter, c: egui::Pos2, color: egui::Color32) {
    let stroke = egui::Stroke::new(1.5, color);
    p.circle_stroke(c, 8.0, stroke);
    p.line_segment([c + vec2(0.0, 4.0), c - vec2(0.0, 4.0)], stroke);
    p.add(egui::Shape::line(
        vec![c - vec2(4.0, 0.0), c - vec2(0.0, 4.0), c + vec2(4.0, 0.0)],
        stroke,
    ));
}

fn update_panel(
    ui: &mut egui::Ui,
    theme: &Theme,
    logo: &Logo,
    updates: &Updates,
    available: Option<&Offer>,
) -> Option<Action> {
    let check = updates.checked();
    let current = update::current();
    let title = match available {
        Some(offer) => match offer.state {
            State::Installing => format!("Installing Omacus {}…", offer.version),
            State::Installed { .. } => format!("Omacus {} is installed", offer.version),
            _ => format!("Omacus {} is available", offer.version),
        },
        None if check == Check::Done => "You’re up to date".into(),
        None => format!("Omacus {current}"),
    };
    ui.horizontal(|ui| {
        ui.add(egui::Image::new((
            logo.large.id(),
            vec2(HIT + SPACE_2, HIT + SPACE_2),
        )));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = SPACE_1;
            if available.is_some() || check == Check::Done {
                ui.label(
                    RichText::new(format!("Running version {current}"))
                        .size(TYPE_CAPTION)
                        .color(theme.dim),
                );
            }
            ui.label(RichText::new(title).size(TYPE_DISPLAY).color(theme.text()));
        });
    });
    let mut action = None;
    let method = update::method();
    let state = available.map(|offer| &offer.state);
    match state {
        Some(State::Installed {
            restart_error: Some(error),
        }) => {
            ui.label(RichText::new(error).color(theme.danger()));
        }
        Some(State::Installed { .. }) => {
            ui.label("Omacus will save your pages on this computer before restarting.");
        }
        Some(State::Failed(error)) => {
            ui.label(
                RichText::new(format!("Couldn’t install the update. {error}"))
                    .color(theme.danger()),
            );
        }
        Some(State::Available) if method == Method::Download => {
            ui.label("Use your package manager or download the package for your system.");
        }
        Some(State::Available) => {
            ui.label("Install now and restart when you’re ready.");
        }
        _ => {}
    }
    let can_check = !matches!(state, Some(State::Installing | State::Installed { .. }));
    if can_check && check == Check::Failed {
        let message = if available.is_some() {
            "Couldn’t check for updates. Showing the last version found."
        } else {
            "Couldn’t check for updates. Try again when you’re online."
        };
        ui.label(RichText::new(message).color(theme.danger()));
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(SPACE_2, SPACE_2);
        if let Some(offer) = available {
            let version = &offer.version;
            let download = |ui: &mut egui::Ui| {
                ui.ctx().open_url(egui::OpenUrl::new_tab(format!(
                    "{}/tag/v{version}",
                    update::RELEASES_URL
                )));
            };
            ui.push_id((version, std::mem::discriminant(&offer.state)), |ui| {
                match &offer.state {
                    State::Installing => {
                        ui.spinner();
                    }
                    State::Installed { restart_error } => {
                        let label = if restart_error.is_some() {
                            "Retry save and restart"
                        } else {
                            "Save and restart"
                        };
                        if design::primary(ui, theme, label).clicked() {
                            action = Some(Action::Restart);
                        }
                    }
                    _ if method == Method::Download => {
                        if design::primary(ui, theme, "Open downloads").clicked() {
                            download(ui);
                        }
                    }
                    _ => {
                        let retry = matches!(offer.state, State::Failed(_));
                        let label = if retry {
                            "Retry install"
                        } else {
                            "Install update"
                        };
                        if design::primary(ui, theme, label).clicked() {
                            let ctx = ui.ctx().clone();
                            updates.install(version, move || ctx.request_repaint());
                        }
                        if retry && design::quiet(ui, theme, "Open downloads").clicked() {
                            download(ui);
                        }
                    }
                }
                if design::quiet(ui, theme, "Later").clicked() {
                    action = Some(Action::Later(version.clone()));
                }
            });
        }
        if can_check {
            if check == Check::Checking {
                ui.spinner();
                ui.label("Checking…");
            } else {
                let label = match check {
                    Check::Failed => "Try again",
                    Check::Idle if available.is_none() => "Check for updates",
                    _ => "Check again",
                };
                if design::quiet(ui, theme, label).clicked() {
                    let ctx = ui.ctx().clone();
                    updates.check_now(move || ctx.request_repaint());
                }
            }
        }
    });
    let version = available.map_or(current, |offer| offer.version.as_str());
    settings::card(ui, theme, |ui| {
        if available.is_some() {
            let ctx = ui.ctx().clone();
            ui.label(
                RichText::new(format!("What’s new in {version}"))
                    .size(TYPE_LABEL)
                    .color(theme.text()),
            );
            let text = match updates.notes(version, move || ctx.request_repaint()) {
                Notes::Loading => "Loading release notes…".into(),
                Notes::Unavailable => "The preview isn’t available.".into(),
                Notes::Highlight(text) => text,
            };
            ui.label(RichText::new(text).size(TYPE_BODY).color(theme.dim));
        }
        ui.hyperlink_to("Full release notes", update::notes_url(version));
    });
    action
}

fn about(ui: &mut egui::Ui, theme: &Theme, logo: &Logo, tab: &mut Tab) {
    ui.spacing_mut().item_spacing.y = SPACE_1;
    for page in [Tab::Keyboard, Tab::Syntax, Tab::Tips] {
        if link_row(ui, theme, page, None, false, false) {
            *tab = page;
        }
        ui.separator();
    }
    ui.add_space(SPACE_3);
    ui.horizontal(|ui| {
        ui.add(egui::Image::new((logo.large.id(), vec2(48.0, 48.0))));
        ui.vertical(|ui| {
            ui.label(
                RichText::new(format!("Omacus {}", update::current()))
                    .size(TYPE_TITLE)
                    .color(theme.text()),
            );
            ui.label(
                RichText::new("Math, the way you write it.")
                    .size(TYPE_BODY)
                    .color(theme.dim),
            );
        });
    });
    if design::quiet(ui, theme, "Updates").clicked() {
        *tab = open_updates(ui.ctx());
    }
    ui.add_space(SPACE_3);
    settings::card(ui, theme, |ui| {
        ui.label(RichText::new("Private by design").size(TYPE_LABEL));
        ui.label(RichText::new("Your pages stay on this computer. Sync sends an encrypted copy that the server can’t read. No account or tracking. Omacus also goes online for exchange rates and update checks.").size(TYPE_BODY).color(theme.dim));
    });
    ui.add_space(SPACE_3);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(SPACE_4, SPACE_1);
        for (label, url) in [
            ("Website", SITE.to_string()),
            ("Docs", format!("{SITE}/docs/")),
            ("What's new", update::UPDATES_PAGE.to_string()),
            ("Privacy", format!("{SITE}/privacy/")),
            ("Report an issue", format!("{REPO}/issues/new/choose")),
            ("Source code", REPO.to_string()),
        ] {
            let link = egui::Button::new(RichText::new(label).size(TYPE_BODY).color(theme.accent))
                .frame(false);
            let resp = ui.add(link);
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            }
        }
    });
    ui.add_space(SPACE_5);
    ui.label(
        RichText::new("Free and open source under the MIT license. Math by fend.")
            .size(TYPE_CAPTION)
            .color(theme.comment),
    );
}

fn heading(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    ui.add_space(SPACE_2);
    ui.label(RichText::new(text).size(TYPE_LABEL).color(theme.text()));
}

fn pair(ui: &mut egui::Ui, left: RichText, right: RichText) {
    let width = ui.available_width();
    if width < 520.0 {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = SPACE_1;
            ui.label(left);
            ui.label(right);
        });
    } else {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(width * 0.45);
                ui.label(left);
            });
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.label(right);
            });
        });
    }
}

fn matches_shortcut(query: &str, section: &str, key: &str, what: &str) -> bool {
    query.is_empty()
        || [section, key, what, &keys(key)]
            .iter()
            .any(|s| s.to_lowercase().contains(query))
}

pub fn shortcut_search_id() -> egui::Id {
    egui::Id::unique("shortcut-search")
}

fn keyboard(ui: &mut egui::Ui, theme: &Theme, search: &mut Option<String>) {
    ui.spacing_mut().item_spacing.y = SPACE_2;
    let focus = search.is_none();
    let query = search.get_or_insert_default();
    let field = ui.add(
        egui::TextEdit::singleline(query)
            .id(shortcut_search_id())
            .hint_text("Search shortcuts or actions")
            .desired_width(f32::INFINITY)
            .margin(Margin::same(SPACE_2 as i8)),
    );
    if focus {
        field.request_focus();
    }
    if focus || field.changed() {
        field.scroll_to_me(None);
    }
    let query = query.trim().to_lowercase();
    let mut any = false;
    for (section, shortcuts) in KEYS {
        let mut first = true;
        for (key, what) in *shortcuts {
            if key.starts_with("Super") && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none()
                || !matches_shortcut(&query, section, key, what)
            {
                continue;
            }
            if first {
                heading(ui, theme, section);
                first = false;
                any = true;
            }
            pair(
                ui,
                RichText::new(keys(key))
                    .monospace()
                    .size(TYPE_BODY)
                    .color(theme.accent),
                RichText::new(*what).size(TYPE_BODY).color(theme.dim),
            );
            ui.separator();
        }
    }
    if !any {
        ui.label(
            RichText::new("No matching shortcuts. Try a key or an action, like Copy.")
                .color(theme.dim),
        );
    }
}

fn syntax(ui: &mut egui::Ui, theme: &Theme, engine: &Engine) -> bool {
    ui.spacing_mut().item_spacing.y = SPACE_2;
    ui.label(RichText::new("Every result below is calculated live.").color(theme.dim));
    let open = design::quiet(ui, theme, "Open as a page")
        .on_hover_text("Create a new page with all these examples")
        .clicked();

    // The examples' answers, worked out once a minute rather than every frame (the
    // minute keeps the clock examples current).
    let minute = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 60);
    let results: Vec<Vec<String>> = ui.ctx().memory_mut(|m| {
        m.data
            .get_temp_mut_or_insert_with(egui::Id::unique(("omacus-help-answers", minute)), || {
                SYNTAX
                    .iter()
                    .map(|(_, lines)| {
                        engine
                            .eval_document(&lines.join("\n"))
                            .into_iter()
                            .map(|r| r.display)
                            .collect()
                    })
                    .collect::<Vec<Vec<String>>>()
            })
            .clone()
    });
    for ((group, lines), results) in SYNTAX.iter().zip(&results) {
        heading(ui, theme, group);
        for (line, result) in lines.iter().zip(results) {
            pair(
                ui,
                RichText::new(*line).monospace().color(theme.foreground),
                RichText::new(result.as_str())
                    .monospace()
                    .color(theme.accent),
            );
        }
    }
    open
}

fn tips(ui: &mut egui::Ui, theme: &Theme) {
    ui.spacing_mut().item_spacing.y = SPACE_2;
    for (title, body) in TIPS {
        ui.add_space(SPACE_2);
        ui.label(RichText::new(*title).size(TYPE_TITLE).color(theme.accent));
        let mut job = egui::text::LayoutJob::default();
        // `code` spans are highlighted.
        let data =
            dirs::data_dir().map_or_else(String::new, |d| d.join("omacus").display().to_string());
        let theme_path =
            Theme::user_theme_path().map_or_else(String::new, |p| p.display().to_string());
        let body = keys(body)
            .replace("{data}", &data)
            .replace("{theme}", &theme_path);
        for (i, part) in body.split('`').enumerate() {
            let (color, family) = if i % 2 == 1 {
                (theme.keyword, egui::FontFamily::Monospace)
            } else {
                (theme.foreground, egui::FontFamily::Proportional)
            };
            job.append(
                part,
                0.0,
                egui::TextFormat::simple(FontId::new(TYPE_LABEL, family), color),
            );
        }
        job.wrap.max_width = ui.available_width();
        ui.label(job);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omacus_engine::Rates;

    #[test]
    fn settings_keeps_its_position_when_sync_content_changes_size() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(980.0, 600.0));
        let size = vec2(860.0, 540.0);
        let id = egui::Id::unique("test-settings-position");
        let mut positions = Vec::new();
        for extra in [0.0, 30.0, 0.0, 30.0, 0.0] {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    let rect = egui::Modal::new(id)
                        .area(settings_area(id, screen, size))
                        .show(ui.ctx(), |ui| {
                            ui.set_min_size(size + vec2(extra, extra));
                        })
                        .response
                        .rect;
                    positions.push(rect.min);
                },
            );
            output.textures_delta.clear();
        }
        assert!(
            positions.windows(2).all(|pair| pair[0] == pair[1]),
            "{positions:?}"
        );
    }

    #[test]
    fn help_says_page_not_sheet() {
        let mut text = String::new();
        for (group, rows) in KEYS {
            text.push_str(group);
            for (keys, what) in *rows {
                text.push_str(keys);
                text.push_str(what);
            }
        }
        for (title, body) in TIPS {
            text.push_str(title);
            text.push_str(body);
        }
        text.push_str("Open as a page");
        text.push_str("Your pages stay on this computer");
        assert!(
            !text.to_lowercase().contains("sheet"),
            "help still says sheet: {text}"
        );
        assert!(
            text.contains("Ctrl+Space"),
            "help should say how to accept a suggestion with Enter"
        );
        assert!(
            text.contains("comment colour"),
            "help should say that a # comment is coloured"
        );
    }

    #[test]
    fn every_example_has_a_result() {
        let engine = Engine::new(Rates::fixed(&[
            ("USD", 1.0),
            ("EUR", 0.9),
            ("INR", 83.0),
            ("GBP", 0.78),
            ("JPY", 150.0),
            ("CAD", 1.36),
        ]));
        for (group, lines) in SYNTAX {
            let results = engine.eval_document(&lines.join("\n"));
            for (line, r) in lines.iter().zip(results) {
                let is_note = omacus_engine::is_header(line) || line.starts_with("//");
                assert_eq!(
                    r.display.is_empty(),
                    is_note,
                    "{group}: {line:?} -> {:?}",
                    r.display
                );
            }
        }
    }

    #[test]
    fn sync_sits_between_settings_and_keyboard() {
        let rail = super::rail();
        assert_eq!(
            rail,
            &[
                Tab::Appearance,
                Tab::Sync,
                Tab::Privacy,
                Tab::Data,
                Tab::Updates,
                Tab::About
            ]
        );
        let settings = rail.iter().position(|tab| *tab == Tab::Appearance).unwrap();
        let sync = rail.iter().position(|tab| *tab == Tab::Sync).unwrap();
        let keyboard = rail
            .iter()
            .position(|tab| *tab == Tab::Keyboard.section())
            .unwrap();
        assert_eq!(sync, settings + 1);
        assert_eq!(keyboard, rail.len() - 1);
        assert!(Tab::from_name("sync") == Tab::Sync);
    }

    #[test]
    fn compact_index_and_direct_routes_have_a_way_back() {
        for size in [vec2(420.0, 220.0), vec2(420.0, 800.0), vec2(844.0, 390.0)] {
            assert!(compact(size));
        }
        assert!(!compact(vec2(800.0, 470.0)));
        assert!(!compact(vec2(980.0, 600.0)));
        for tab in rail() {
            assert_eq!(tab.back(true), Some(Tab::Settings));
            assert_eq!(tab.back(false), None);
        }
        assert_eq!(Tab::Settings.back(true), None);
        for name in ["keyboard", "syntax", "tips"] {
            assert_eq!(Tab::from_name(name).back(true), Some(Tab::About));
            assert_eq!(Tab::from_name(name).back(false), Some(Tab::About));
        }
    }

    #[test]
    fn shortcut_descriptions_fit_below_keys_on_narrow_windows() {
        let ctx = egui::Context::default();
        let mut search = Some("password".to_owned());
        let mut output = ctx.run_ui(Default::default(), |ui| {
            ui.set_width(320.0);
            keyboard(ui, &Theme::dark(), &mut search);
        });
        let bounds = |prefix: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| {
                    if let egui::Shape::Text(text) = &shape.shape
                        && text.galley.text().starts_with(prefix)
                    {
                        Some(egui::Rect::from_min_size(text.pos, text.galley.size()))
                    } else {
                        None
                    }
                })
                .unwrap()
        };
        let key = bounds("Lock…");
        let description = bounds("Password-lock");
        assert!(description.top() > key.bottom());
        assert_eq!(key.left(), description.left());
        assert!(description.width() <= 320.0);
        output.textures_delta.clear();
    }
}
