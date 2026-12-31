use super::*;
use crate::sheets::{LayoutUndo, Node, Organization};
use egui::{Button, RichText, Ui};
use theme::token::{HIT, SPACE_1, SPACE_2, SPACE_3, SPACE_4, TYPE_BODY, TYPE_CAPTION, TYPE_TITLE};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Panel {
    RenamePage,
    RenameFolder,
    Page,
    Folder,
    Move,
    Bring,
    NewFolder,
    CreateAndMove,
    NewPage,
    Remove,
}

impl Panel {
    fn labels(self) -> (&'static str, Option<&'static str>) {
        match self {
            Self::RenamePage => ("Rename page", Some("Rename")),
            Self::RenameFolder => ("Rename folder", Some("Rename")),
            Self::Page => ("Page settings", Some("Save")),
            Self::Folder => ("Folder settings", Some("Save")),
            Self::Move => ("Move page to", None),
            Self::Bring => ("Move a page here", None),
            Self::NewFolder => ("New folder", Some("Create folder")),
            Self::CreateAndMove => ("New folder", Some("Create and move")),
            Self::NewPage => ("New page", Some("Create page")),
            Self::Remove => ("Remove folder?", Some("Remove folder")),
        }
    }
}

pub(super) struct Options {
    panel: Panel,
    id: String,
    parent: Option<String>,
    original: String,
    name: String,
    replace: bool,
    inline: Option<bool>,
    alphabetical: bool,
    references: usize,
    focus: bool,
    error: String,
}

fn first_line(text: &str) -> &str {
    text.lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
}

fn plain_heading(engine: &Engine, line: &str) -> bool {
    engine::is_header(line)
        && !line.contains(['@', '=', '\n', '\r'])
        && !line.contains("//")
        && !line.trim_start_matches([' ', '\t', '#']).contains('#')
        && engine
            .eval_document(line)
            .first()
            .is_some_and(|r| matches!(r.kind, Kind::Header))
}

fn title_line(engine: &Engine, title: &str) -> String {
    let header = format!("# {title}");
    if plain_heading(engine, &header) {
        header
    } else {
        format!("// {title}")
    }
}

fn retitle(text: &str, title: &str, replace: bool) -> String {
    let line = first_line(text);
    let start = text.find(line).unwrap_or_default();
    if replace {
        format!("{}{title}{}", &text[..start], &text[start + line.len()..])
    } else {
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        format!("{title}{newline}{text}")
    }
}

fn hint(ui: &mut Ui, theme: &Theme, text: impl Into<String>) {
    ui.label(
        RichText::new(text)
            .size(TYPE_CAPTION)
            .color(theme.text_secondary()),
    );
}

fn card(ui: &mut Ui, theme: &Theme, content: impl FnOnce(&mut Ui)) {
    design::popup_pad(theme, Margin::same(SPACE_3 as i8))
        .shadow(egui::Shadow::NONE)
        .fill(theme.background)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}

fn choice(ui: &mut Ui, text: &str) -> bool {
    ui.add(
        Button::new(RichText::new(text).size(TYPE_BODY))
            .min_size(vec2(ui.available_width(), HIT))
            .wrap(),
    )
    .clicked()
}

fn short_menu(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    let height = ui.ctx().content_rect().height();
    if height < HIT * 13.0 {
        ui.set_width(HIT * 7.5);
        egui::ScrollArea::vertical()
            .max_height(height - HIT)
            .show(ui, contents);
    } else {
        contents(ui);
    }
}

fn segments<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, items: &[(T, &str)]) {
    ui.columns(items.len(), |columns| {
        for (ui, (item, label)) in columns.iter_mut().zip(items) {
            if ui
                .add(
                    Button::selectable(*item == *value, *label)
                        .min_size(vec2(ui.available_width(), HIT)),
                )
                .clicked()
            {
                *value = *item;
            }
        }
    });
}

impl OmacusApp {
    pub(super) fn inline_answers(&self) -> bool {
        self.inline_answers_for(&self.store.sheets[self.store.active].id)
    }

    pub(super) fn inline_answers_for(&self, id: &str) -> bool {
        self.store
            .views
            .inline
            .get(id)
            .copied()
            .unwrap_or(self.settings.hide_answers)
    }

    pub(super) fn sorted_parent(&self, id: &str) -> bool {
        self.store
            .folder_of(id)
            .is_some_and(|p| self.store.views.alphabetical.contains(&p))
    }

    fn folder_path(&self, id: Option<&str>) -> String {
        let mut path = vec![];
        let mut next = id.map(str::to_owned);
        while let Some(id) = next {
            path.push(
                self.store
                    .folder_name(&id)
                    .unwrap_or_else(|| "Missing folder".into()),
            );
            next = self.store.folder_of(&id);
        }
        path.push(
            if self.sync.grouped() {
                self.sync.vault_name()
            } else {
                "On this device"
            }
            .to_owned(),
        );
        path.reverse();
        path.join(" / ")
    }

    fn identity(&self, id: &str) -> (String, String) {
        let path = self.folder_path(self.store.folder_of(id).as_deref());
        if let Some(i) = self.store.idx(id) {
            let sheet = &self.store.sheets[i];
            let path = if self.sync.in_set(id) {
                path
            } else {
                "On this device".into()
            };
            let detail = if self.store.concealed(id) {
                path
            } else {
                format!("{path}  ·  @{}", sheet.handle)
            };
            (sheet.heading(), detail)
        } else {
            let count = self.store.pages_in_folder(id).len();
            (
                self.store.folder_name(id).unwrap_or_default(),
                format!(
                    "{path}  ·  {count} {}",
                    if count == 1 { "page" } else { "pages" }
                ),
            )
        }
    }

    fn target(&self, ui: &mut Ui, id: &str) {
        let (name, detail) = self.identity(id);
        ui.add(egui::Label::new(RichText::new(&name).size(TYPE_BODY).strong()).truncate())
            .on_hover_text(name);
        let mut job = sidebar_label_job(
            &detail,
            FontId::proportional(TYPE_CAPTION),
            self.theme.dim,
            ui.available_width(),
        );
        job.wrap.max_rows = 2;
        job.wrap.break_anywhere = false;
        ui.add(egui::Label::new(job).wrap()).on_hover_text(detail);
    }

    pub(super) fn mark_target(
        &self,
        ui: &Ui,
        row: &egui::Response,
        dots: &egui::Response,
        id: &str,
        open: bool,
    ) {
        let marked =
            open || row.context_menu_opened() || self.options.as_ref().is_some_and(|o| o.id == id);
        if marked || dots.has_focus() {
            ui.painter().rect_stroke(
                row.rect,
                design::radius_row(),
                egui::Stroke::new(1.0, self.theme.accent),
                egui::StrokeKind::Inside,
            );
        }
        dots_button(ui, dots, &self.theme, marked);
    }

    fn menu_header(&self, ui: &mut Ui, id: &str) {
        ui.set_width(HIT * 7.5);
        ui.spacing_mut().interact_size.y = HIT;
        ui.spacing_mut().item_spacing.y = SPACE_1;
        self.target(ui, id);
        ui.separator();
    }

    pub(super) fn page_options(
        &self,
        ui: &mut Ui,
        i: usize,
        row: bool,
        action: &mut Option<SheetAction>,
    ) {
        short_menu(ui, |ui| self.page_commands(ui, i, row, action));
    }

    fn page_commands(&self, ui: &mut Ui, i: usize, row: bool, action: &mut Option<SheetAction>) {
        let id = &self.store.sheets[i].id;
        self.menu_header(ui, id);
        if ui.button("Rename page…").clicked() {
            *action = Some(SheetAction::Options(Panel::RenamePage, id.clone()));
        }
        if !row
            && ui
                .add(Button::new("Rename variable").shortcut_text("F2"))
                .clicked()
        {
            *action = Some(SheetAction::Rename);
        }
        if ui.button("Move to…").clicked() {
            *action = Some(SheetAction::MoveTo(i));
        }
        ui.separator();
        if ui.button("Page settings…").clicked() {
            *action = Some(SheetAction::Options(Panel::Page, id.clone()));
        }
        let mut more = |ui: &mut Ui| {
            short_menu(ui, |ui| {
                let (first, last) = self.store.at_sibling_edge(i);
                let manual = !self.sorted_parent(id);
                let in_set = self.sync.grouped().then(|| self.sync.in_set(id));
                sheet_menu(
                    ui,
                    i,
                    manual && !first,
                    manual && !last,
                    self.page_menu(i),
                    in_set,
                    action,
                );
            })
        };
        if row || ui.ctx().content_rect().height() < HIT * 20.0 {
            ui.menu_button("More", more);
        } else {
            more(ui);
        }
    }

    pub(super) fn folder_options(&self, ui: &mut Ui, id: &str, action: &mut Option<SheetAction>) {
        short_menu(ui, |ui| self.folder_commands(ui, id, action));
    }

    fn folder_commands(&self, ui: &mut Ui, id: &str, action: &mut Option<SheetAction>) {
        self.menu_header(ui, id);
        for (label, panel) in [
            ("New page here…", Panel::NewPage),
            ("Move a page here…", Panel::Bring),
            ("New subfolder…", Panel::NewFolder),
            ("Rename folder…", Panel::RenameFolder),
            ("Folder settings…", Panel::Folder),
        ] {
            if panel == Panel::NewFolder && !self.store.can_nest_folder(Some(id)) {
                continue;
            }
            if panel == Panel::RenameFolder {
                ui.separator();
            }
            if ui.button(label).clicked() {
                *action = Some(SheetAction::Options(panel, id.to_owned()));
            }
        }
        ui.separator();
        if ui.button("Remove folder…").clicked() {
            *action = Some(SheetAction::Options(Panel::Remove, id.to_owned()));
        }
        if ui
            .button(RichText::new("Delete folder and pages…").color(self.theme.danger()))
            .clicked()
        {
            *action = Some(SheetAction::DeleteFolder(id.to_owned()));
        }
    }

    pub(super) fn check_folder_delete(&self, id: &str) -> Result<(), String> {
        if self.store.folder_lock(id).is_some()
            || self
                .store
                .contents(id)
                .iter()
                .any(|n| matches!(n, Node::Folder { lock: Some(_), .. }))
            || self
                .store
                .pages_in_folder(id)
                .iter()
                .any(|page| self.store.page_lock(page).is_some())
        {
            return Err("This folder contains password protection. Move protected items out or manage their passwords first.".into());
        }
        Ok(())
    }

    pub(super) fn open_options(&mut self, panel: Panel, id: String) {
        egui::Popup::close_all(&self.ctx);
        self.switcher = None;
        self.popup = None;
        self.focus_editor = false;
        let mut original = String::new();
        let mut name = String::new();
        let mut replace = false;
        if panel == Panel::RenamePage
            && let Some(i) = self.store.idx(&id)
        {
            if self.refuse_locked(i) {
                self.focus_editor = true;
                return;
            }
            let page = &self.store.sheets[i];
            original = first_line(&page.text).to_owned();
            replace = plain_heading(&self.engine, &original);
            if replace {
                name = page.heading();
            }
        } else if panel == Panel::RenameFolder {
            original = self.store.folder_name(&id).unwrap_or_default();
            name.clone_from(&original);
        }
        let parent = (panel == Panel::NewFolder && !id.is_empty()).then(|| id.clone());
        let mut references = 0;
        if panel == Panel::Page
            && let Some(i) = self.store.idx(&id)
            && !self.store.concealed(&id)
        {
            let handle = &self.store.sheets[i].handle;
            references = self
                .store
                .sheets
                .iter()
                .filter(|s| {
                    s.id != id
                        && s.revealed()
                        && engine::xref::referenced_handles(&s.text)
                            .any(|h| h.eq_ignore_ascii_case(handle))
                })
                .count();
        }
        self.options = Some(Options {
            panel,
            references,
            parent,
            name,
            original,
            replace,
            focus: true,
            inline: self.store.views.inline.get(&id).copied(),
            alphabetical: self.store.views.alphabetical.contains(&id),
            id,
            error: String::new(),
        });
    }

    fn rename_page(&mut self, options: &Options, new_title: &str) -> Result<(), String> {
        let id = &options.id;
        let index = self.store.idx(id).ok_or("This page is no longer here.")?;
        if self.store.concealed(id) {
            return Err("Unlock this page first.".into());
        }
        let sheet = &mut self.store.sheets[index];
        if first_line(&sheet.text) != options.original {
            return Err("The first line changed. Cancel and open Rename page again.".into());
        }
        let updated = retitle(&sheet.text, new_title, options.replace);
        if sheet.text == updated {
            return Ok(());
        }
        let editor = sheet_editor_id(id);
        let mut state = TextEdit::load_state(&self.ctx, editor).unwrap_or_default();
        let mut range = state
            .cursor
            .char_range()
            .unwrap_or_else(|| CCursorRange::one(CCursor::new(sheet.cursor)));
        let mut undoer = state.undoer();
        undoer.add_undo(&(range, sheet.text.clone()));
        state.set_undoer(undoer);
        let shift = |at| crate::sheets::carry_cursor(&sheet.text, &updated, at);
        range.primary.index = egui::text::CharIndex(shift(range.primary.index.into()));
        range.secondary.index = egui::text::CharIndex(shift(range.secondary.index.into()));
        sheet.cursor = shift(sheet.cursor);
        state.cursor.set_char_range(Some(range));
        state.store(&self.ctx, editor);
        sheet.text = updated;
        sheet.mark_dirty();
        if index == self.store.active {
            self.page_find.refresh(&sheet.text);
            self.ref_base = None;
            self.ref_prompt = None;
            self.results.clear();
            self.evaluate();
        }
        self.touched();
        Ok(())
    }

    fn note_layout(&mut self, undo: &LayoutUndo) {
        if let Some(first) = undo.moved.first() {
            let parent = self.store.folder_of(first);
            self.sync.set_places(
                undo.moved
                    .iter()
                    .map(|page| (page.as_str(), parent.as_deref())),
            );
        }
        self.touched();
    }

    pub(super) fn undo_layout(&mut self, undo: &LayoutUndo) {
        if undo.moved.iter().any(|id| !self.sync.in_set(id)) {
            self.toast = Some(Toast::error(
                "The vault changed. Nothing was undone.".into(),
            ));
        } else if let Err(error) = self.store.undo_layout(undo) {
            self.toast = Some(Toast::error(error));
        } else {
            self.note_layout(undo);
        }
        self.focus_editor = true;
    }

    fn organize(&mut self, change: Organization<'_>, message: String) -> Result<(), String> {
        let undo = self.store.organize(change)?;
        self.note_layout(&undo);
        self.toast = Some(Toast {
            layout: Some(undo),
            ..Toast::undo(message)
        });
        Ok(())
    }

    fn commit_options(&mut self, o: &Options, picked: Option<&str>) -> Result<(), String> {
        let id = o.id.as_str();
        let name = o.name.trim();
        let parent = o.parent.as_deref();
        match o.panel {
            Panel::RenamePage | Panel::NewPage => {
                if name.is_empty() || name.contains(['\n', '\r']) || name.starts_with(['#', '/']) {
                    return Err("Enter a page title on one line without a leading # or /.".into());
                }
                let title = title_line(&self.engine, name);
                if o.panel == Panel::RenamePage {
                    return self.rename_page(o, &title);
                }
                let text = format!("{title}\n");
                if !self.store.new_sheet_in(Some(id), &text) {
                    return Err("Unlock the destination folder before creating a page.".into());
                }
                self.store.expand_folder(id);
                self.store.set_cursor(text.chars().count());
                self.side_query.clear();
                self.page_preview = None;
                self.sheet_switched();
            }
            Panel::RenameFolder => {
                if self.store.folder_name(id).as_deref() != Some(&o.original) {
                    return Err("The name changed. Cancel and open Rename folder again.".into());
                }
                self.organize(
                    Organization::Rename(id, name),
                    format!("Renamed folder to “{name}”"),
                )?;
            }
            Panel::NewFolder | Panel::CreateAndMove => {
                let page = (o.panel == Panel::CreateAndMove).then_some(id);
                if page.is_some() && !self.sync.in_set(id) {
                    return Err("Move this page to the synced vault first.".into());
                }
                let message = if page.is_some() {
                    format!("Created “{name}” and moved the page")
                } else {
                    format!("Created “{name}”")
                };
                self.organize(Organization::Create { name, parent, page }, message)?;
                self.side_query.clear();
                if self.sync.grouped() && self.side_scope == SidePass::Here {
                    self.side_scope = SidePass::Vault;
                }
            }
            Panel::Page | Panel::Folder => {
                let mut views = self.store.views.clone();
                if o.panel == Panel::Folder {
                    if o.alphabetical {
                        views.alphabetical.insert(id.to_owned());
                    } else {
                        views.alphabetical.remove(id);
                    }
                } else if let Some(inline) = o.inline {
                    views.inline.insert(id.to_owned(), inline);
                } else {
                    views.inline.remove(id);
                }
                self.store.save_views(views)?;
            }
            Panel::Remove => {
                self.organize(
                    Organization::Remove(id),
                    "Removed the folder. Kept its contents.".into(),
                )?;
            }
            Panel::Move | Panel::Bring => {
                let (page, destination) = if o.panel == Panel::Bring {
                    (picked.ok_or("Choose a page.")?, Some(id))
                } else {
                    (id, picked)
                };
                if !self.sync.in_set(page) {
                    return Err("Move this page to the synced vault first.".into());
                }
                let message = format!(
                    "Moved “{}” to {}",
                    self.identity(page).0,
                    self.folder_path(destination)
                );
                self.organize(Organization::Move(page, destination), message)?;
            }
        }
        Ok(())
    }

    fn contents_preview(&self, ui: &mut Ui, o: &Options) {
        let mut entries: Vec<_> = self
            .store
            .contents(&o.id)
            .iter()
            .map(|n| match n {
                Node::Page { id } => {
                    let (name, detail) = self.identity(id);
                    if o.panel == Panel::Remove {
                        format!("{name}  ·  {detail}")
                    } else {
                        name
                    }
                }
                Node::Folder { name, .. } => format!("{name} /"),
            })
            .collect();
        if o.alphabetical {
            entries.sort_by_cached_key(|s| s.to_lowercase());
        }
        if entries.is_empty() {
            hint(ui, &self.theme, "This folder is empty.");
        } else {
            ui.label(
                RichText::new(entries.join(if o.panel == Panel::Remove {
                    "\n"
                } else {
                    "  ·  "
                }))
                .color(self.theme.dim)
                .size(TYPE_BODY),
            );
        }
    }

    fn item_settings(&self, ui: &mut Ui, o: &mut Options, action: &mut Option<SheetAction>) {
        let theme = &self.theme;
        let id = &o.id.clone();
        let page = self.store.idx(id);
        let mut changed = false;
        card(ui, theme, |ui| {
            if let Some(i) = page {
                ui.strong("Answers");
                segments(
                    ui,
                    &mut o.inline,
                    &[
                        (None, "App default"),
                        (Some(false), "Column"),
                        (Some(true), "Inline"),
                    ],
                );
                let default = if self.settings.hide_answers {
                    "Inline"
                } else {
                    "Column"
                };
                if self.store.active == i
                    && self.results_exact
                    && self.results_text == self.store.sheets[i].text
                    && let Some((line, result)) =
                        self.store.sheets[i].text.lines().zip(&self.results).find(
                            |(line, result)| {
                                line.chars().count() < 20
                                    && !result.stale
                                    && !result.display.is_empty()
                                    && result.display.chars().count() < 12
                            },
                        )
                {
                    ui.horizontal(|ui| {
                        ui.monospace(line);
                        let answer = RichText::new(&result.display)
                            .monospace()
                            .color(theme.accent);
                        if o.inline.unwrap_or(self.settings.hide_answers) {
                            ui.label(answer);
                        } else {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| ui.label(answer),
                            );
                        }
                    });
                }
                hint(
                    ui,
                    theme,
                    format!("Only this page on this device. The app default is {default}."),
                );
                changed = o.inline != self.store.views.inline.get(id).copied();
                ui.separator();
                ui.horizontal(|ui| {
                    ui.strong("Reference handle");
                    if !self.store.concealed(id)
                        && ui.add_enabled(!changed, Button::new("Change…")).clicked()
                    {
                        *action = Some(SheetAction::Handle(i));
                    }
                });
                if self.store.concealed(id) {
                    hint(ui, theme, "Unlock this page to see its handle.");
                } else {
                    ui.monospace(format!("@{}", self.store.sheets[i].handle));
                    let uses = match o.references {
                        0 => "No visible references.".to_owned(),
                        1 => "Used by 1 visible page.".to_owned(),
                        n => format!("Used by {n} visible pages."),
                    };
                    hint(
                        ui,
                        theme,
                        format!("{uses} Renaming the page keeps this handle."),
                    );
                }
            } else {
                ui.strong("Page order");
                segments(ui, &mut o.alphabetical, &[(false, "Manual"), (true, "A–Z")]);
                changed = o.alphabetical != self.store.views.alphabetical.contains(id);
                hint(
                    ui,
                    theme,
                    "Only this folder on this device. Subfolders keep their own order.",
                );
                ui.separator();
                ui.strong("Contents");
                self.contents_preview(ui, o);
            }
        });
        ui.add_space(SPACE_1);
        let (title, detail) = if page.is_some() {
            if self.store.folder_covers_page(id) {
                ("Folder password", "This page uses its folder’s password.")
            } else if self.store.page_lock(id).is_some() {
                ("Page password", "This password protects only this page.")
            } else {
                (
                    "No page password",
                    "A page password protects only this page.",
                )
            }
        } else if self.store.folder_lock(id).is_some() {
            ("Folder password", "Pages with their own password keep it.")
        } else if self
            .store
            .folder_of(id)
            .is_some_and(|p| self.store.folder_lock(&p).is_some())
        {
            (
                "Parent folder password",
                "Pages with their own password keep it.",
            )
        } else {
            (
                "No folder password",
                "A folder password covers pages without their own.",
            )
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong(title);
            ui.add_enabled_ui(!changed, |ui| {
                ui.menu_button("Manage", |ui| {
                    if let Some(i) = page {
                        lock_page_items(ui, i, self.page_menu(i), action);
                    } else {
                        lock_folder_items(
                            ui,
                            id,
                            self.store.folder_lock(id),
                            self.store.any_unlocked(),
                            action,
                        );
                    }
                });
            });
        });
        hint(ui, theme, detail);
        if changed {
            hint(ui, theme, "Save the view before making another change.");
        }
    }

    fn name_options(&self, ui: &mut Ui, o: &mut Options) -> bool {
        let theme = &self.theme;
        let search = o.panel == Panel::Bring;
        let page = matches!(o.panel, Panel::NewPage | Panel::RenamePage);
        if !search {
            ui.strong(if page { "Page title" } else { "Folder name" });
        }
        let field = ui.scope_id().with(("option-name", o.panel, &o.id));
        let focused = ui.ctx().memory(|m| m.has_focus(field));
        let mut frame = design::field(theme).fill(theme.background);
        if !focused && !o.focus {
            frame.stroke = egui::Stroke::new(1.0, theme.border());
        }
        let out = frame
            .show(ui, |ui| {
                TextEdit::singleline(&mut o.name)
                    .id(field)
                    .font(FontId::monospace(TYPE_TITLE))
                    .frame(Frame::NONE)
                    .hint_text(if search {
                        "Find a page…"
                    } else if page {
                        "Page title"
                    } else {
                        "Folder name"
                    })
                    .desired_width(ui.available_width())
                    .show(ui)
            })
            .inner;
        if std::mem::take(&mut o.focus) {
            place_name_caret(ui.ctx(), &out, o.name.chars().count(), true);
            out.response.scroll_to_me(None);
        }
        if out.response.changed() {
            o.error.clear();
        }
        let name = o.name.trim();
        match o.panel {
            Panel::RenameFolder => hint(
                ui,
                theme,
                "Only the folder name changes. Page titles and handles stay the same.",
            ),
            Panel::RenamePage => {
                card(ui, theme, |ui| {
                    hint(
                        ui,
                        theme,
                        if o.replace {
                            "First heading"
                        } else {
                            "Add a heading above the existing text"
                        },
                    );
                    ui.label(
                        RichText::new(title_line(&self.engine, name))
                            .monospace()
                            .color(theme.accent),
                    );
                    if !o.replace && !o.original.is_empty() {
                        ui.add(egui::Label::new(RichText::new(&o.original).monospace()).truncate());
                    }
                });
                hint(
                    ui,
                    theme,
                    "Keeps the handle and all variable names. To rename a variable, use F2 in the editor.",
                );
            }
            Panel::NewFolder | Panel::CreateAndMove => {
                ui.strong("Inside");
                egui::ComboBox::from_id_salt("inside")
                    .width(ui.available_width())
                    .truncate()
                    .selected_text(self.folder_path(o.parent.as_deref()))
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_value(&mut o.parent, None, self.folder_path(None))
                            .clicked()
                        {
                            o.error.clear();
                        }
                        for folder in self.store.folders().into_iter().filter(|f| f.depth == 1) {
                            if ui
                                .selectable_value(&mut o.parent, Some(folder.id), folder.name)
                                .clicked()
                            {
                                o.error.clear();
                            }
                        }
                    });
                card(ui, theme, |ui| {
                    hint(
                        ui,
                        theme,
                        if o.panel == Panel::CreateAndMove {
                            "After moving"
                        } else {
                            "New location"
                        },
                    );
                    ui.label(self.folder_path(o.parent.as_deref()));
                    ui.indent("folder", |ui| {
                        ui.label(
                            RichText::new(if name.is_empty() { "New folder" } else { name })
                                .color(theme.accent),
                        );
                        if o.panel == Panel::CreateAndMove {
                            ui.indent("page", |ui| ui.label(self.identity(&o.id).0));
                        }
                    });
                });
            }
            _ => {}
        }
        !search && focused && ui.input(|i| i.key_pressed(Key::Enter))
    }

    pub(super) fn show_options(&mut self, ctx: &egui::Context) {
        let Some(mut o) = self.options.take() else {
            return;
        };
        let page = matches!(
            o.panel,
            Panel::RenamePage | Panel::Page | Panel::Move | Panel::CreateAndMove
        );
        let missing = if page {
            self.store.idx(&o.id).is_none()
                || (o.panel == Panel::RenamePage && self.store.concealed(&o.id))
        } else {
            o.panel != Panel::NewFolder && self.store.folder_name(&o.id).is_none()
        };
        if missing {
            self.toast = Some(Toast::error("That item is no longer available.".into()));
            self.focus_editor = true;
            return;
        }
        let theme = &self.theme;
        let (title, confirm) = o.panel.labels();
        let mut action = None;
        let mut cancel = false;
        let mut commit = false;
        let mut picked = None;
        let rect = ctx.content_rect();
        let modal = egui::Modal::new(egui::Id::unique(("item-options", o.panel)))
            .frame(design::dialog_pad(theme, Margin::same(SPACE_4 as i8)))
            .backdrop_color(design::backdrop(theme))
            .show(ctx, |ui| {
                ui.set_width((rect.width() - HIT * 2.0).min(390.0));
                ui.spacing_mut().item_spacing.y = SPACE_2;
                ui.spacing_mut().interact_size.y = HIT;
                ui.label(RichText::new(title).size(TYPE_TITLE).strong());
                egui::ScrollArea::vertical().id_salt(&o.id).min_scrolled_height(HIT).max_height((rect.height() - HIT * 4.5).max(HIT)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if o.panel != Panel::NewFolder {
                        self.target(ui, &o.id);
                        ui.add_space(SPACE_1);
                    }
                    match o.panel {
                        Panel::Page | Panel::Folder => self.item_settings(ui, &mut o, &mut action),
                        Panel::Move if !self.sync.in_set(&o.id) => {
                            hint(ui, theme, "Folders belong to the synced vault. Move this page there first.");
                            if choice(ui, "Move to the synced vault…") && let Some(i) = self.store.idx(&o.id) {
                                action = Some(SheetAction::SyncSet(i, true));
                            }
                        }
                        Panel::Move => {
                            if choice(ui, "New folder…") {
                                action = Some(SheetAction::Options(Panel::CreateAndMove, o.id.clone()));
                            }
                            let current = self.store.folder_of(&o.id);
                            for dest in std::iter::once(None).chain(self.store.folders().into_iter().map(|f| Some(f.id))) {
                                let mut label = self.folder_path(dest.as_deref());
                                if current == dest { label.push_str("  ·  Current"); }
                                ui.push_id(&dest, |ui| {
                                    if ui.add_enabled_ui(current != dest, |ui| choice(ui, &label)).inner {
                                        picked = dest.clone();
                                        commit = true;
                                    }
                                });
                            }
                        }
                        Panel::Bring => {
                            self.name_options(ui, &mut o);
                            let query = o.name.trim().to_lowercase();
                            let mut found = false;
                            for sheet in &self.store.sheets {
                                if !self.sync.in_set(&sheet.id) || self.store.folder_of(&sheet.id).as_ref() == Some(&o.id) { continue; }
                                let (title, detail) = self.identity(&sheet.id);
                                let label = format!("{title}\n{detail}");
                                if label.to_lowercase().contains(&query) {
                                    found = true;
                                    if ui.push_id(&sheet.id, |ui| choice(ui, &label)).inner {
                                        picked = Some(sheet.id.clone());
                                        commit = true;
                                    }
                                }
                            }
                            if !found { hint(ui, theme, "No matching pages in this vault."); }
                        }
                        Panel::Remove => {
                            let path = self.folder_path(self.store.folder_of(&o.id).as_deref());
                            ui.label(format!("Keep everything inside and move it up to {path}. No pages go to Recently deleted."));
                            card(ui, theme, |ui| self.contents_preview(ui, &o));
                            if let Err(error) = self.store.check_removal(&o.id) {
                                o.error = error;
                            }
                        }
                        _ => commit = self.name_options(ui, &mut o),
                    }
                    if !o.error.is_empty() {
                        ui.label(RichText::new(&o.error).color(theme.danger()).size(TYPE_CAPTION));
                    }
                });
                ui.separator();
                ui.allocate_ui_with_layout(vec2(ui.available_width(), HIT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(label) = confirm {
                        if o.panel == Panel::Remove {
                            commit |= ui.add_enabled_ui(o.error.is_empty(), |ui| design::danger(ui, theme, label).clicked()).inner;
                        } else {
                            commit |= design::primary(ui, theme, label).clicked();
                        }
                    }
                    cancel = design::quiet(ui, theme, if o.panel == Panel::CreateAndMove { "Back" } else { "Cancel" }).clicked();
                });
            });
        if cancel || modal.should_close() {
            if o.panel == Panel::CreateAndMove {
                self.open_options(Panel::Move, o.id);
            } else {
                self.focus_editor = true;
            }
        } else if let Some(action) = action {
            self.apply(action);
        } else if commit {
            if let Err(error) = self.commit_options(&o, picked.as_deref()) {
                o.error = error;
                o.focus = true;
                self.options = Some(o);
            } else {
                self.focus_editor = true;
            }
        } else {
            self.options = Some(o);
        }
    }
}
