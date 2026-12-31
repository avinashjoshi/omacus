use super::*;
use egui::RichText;
use theme::token::*;

impl Switcher {
    pub(super) fn next_scope(&mut self, grouped: bool) {
        if grouped {
            self.scope = match self.scope {
                None => Some(SidePass::Vault),
                Some(SidePass::Vault) => Some(SidePass::Here),
                _ => None,
            };
            self.selected = 0;
            self.target = None;
            self.reveal = true;
        }
    }
}

fn excerpt(text: &str, query: &str) -> Option<String> {
    if query.is_empty() {
        return None;
    }
    text.lines().find_map(|line| {
        let line = line.trim();
        let folded = line.to_lowercase();
        let start = folded[..folded.find(query)?]
            .chars()
            .count()
            .saturating_sub(18);
        let mut part: String = line.chars().skip(start).take(90).collect();
        if start > 0 {
            part.insert(0, '…');
        }
        Some(part)
    })
}

impl OmacusApp {
    pub(super) fn location(&self, id: &str) -> String {
        let scope = if self.sync.grouped() && self.sync.in_set(id) {
            self.sync.vault_name()
        } else {
            "On this device"
        };
        let mut path = vec![scope.to_owned()];
        if let Some(folder) = self.store.folder_of(id) {
            if let Some(parent) = self
                .store
                .folder_of(&folder)
                .and_then(|p| self.store.folder_name(&p))
            {
                path.push(parent);
            }
            if let Some(name) = self.store.folder_name(&folder) {
                path.push(name);
            }
        }
        path.join(" / ")
    }

    pub(super) fn switcher_hits(&self) -> Vec<Hit> {
        let Some(sw) = &self.switcher else {
            return vec![];
        };
        let q = sw.query.trim().to_lowercase();
        let mut hits = Vec::new();
        for (matches, title, jump) in [
            (settings_command(&q), "Settings", Jump::Settings),
            (
                q.len() >= 3 && "updates".starts_with(&q),
                "Updates",
                Jump::Updates,
            ),
            (new_folder_command(&q), "New folder", Jump::NewFolder),
            (
                move_folder_command(&q),
                "Move to folder…",
                Jump::MoveToFolder,
            ),
            (rename_command(&q), "Rename variable", Jump::Rename),
        ] {
            if matches {
                hits.push(Hit {
                    title: title.into(),
                    jump,
                    badge: "Command",
                    detail: String::new(),
                });
            }
        }
        let mut pages = Vec::new();
        let mut titles = Vec::new();
        let mut add = |title: String, handle: &str, path: String, body: &str, badge, jump| {
            let detail = if handle.is_empty() {
                path
            } else {
                format!("@{handle}   ·   {path}")
            };
            let snippet = excerpt(body, &q);
            titles.push(title.clone());
            let detail = match snippet {
                Some(line) if !title.to_lowercase().contains(&q) => {
                    format!("{detail}\n{line}")
                }
                _ => detail,
            };
            pages.push(Hit {
                title,
                detail,
                badge,
                jump,
            });
        };
        let scope = sw.scope.unwrap_or(SidePass::All);
        for (i, sheet) in self.store.sheets.iter().enumerate() {
            if !scope.includes(self.sync.grouped(), self.sync.in_set(&sheet.id)) {
                continue;
            }
            let locked = self.store.concealed(&sheet.id);
            add(
                if locked {
                    crate::sheets::LOCKED_TITLE.into()
                } else {
                    sheet.heading()
                },
                if locked { "" } else { &sheet.handle },
                self.location(&sheet.id),
                if self.store.page_lock(&sheet.id).is_some() {
                    ""
                } else {
                    &sheet.text
                },
                if i == self.store.active { "Open" } else { "" },
                Jump::Sheet(sheet.id.clone()),
            );
        }
        if !q.is_empty() && scope == SidePass::All {
            for item in &self.trash {
                add(
                    item.title.clone(),
                    if item.locked { "" } else { &item.handle },
                    "Recently deleted".into(),
                    if item.locked { "" } else { &item.text },
                    "Deleted",
                    Jump::Trash(item.id.clone()),
                );
            }
        }
        let texts: Vec<_> = pages.iter().map(|page| page.detail.as_str()).collect();
        let mut ranked = find_sheets(&titles, &texts, &q);
        ranked.sort_by_key(|&i| matches!(pages[i].jump, Jump::Trash(_)));
        let mut pages: Vec<_> = pages.into_iter().map(Some).collect();
        hits.extend(ranked.into_iter().filter_map(|i| pages[i].take()));
        hits
    }

    pub(super) fn leave_switcher(&mut self, jump: &Jump) {
        let search = self.switcher.take();
        if matches!(jump, Jump::Preview(_) | Jump::Trash(_)) {
            self.return_search = search;
        }
    }

    pub(super) fn show_switcher(&mut self, ctx: &egui::Context) {
        if self.switcher.is_none() {
            return;
        }
        self.refresh_trash(false);
        let theme = &self.theme;
        let hits = self.switcher_hits();
        let sw = self.switcher.as_mut().unwrap();
        if let Some(target) = &sw.target
            && let Some(row) = hits.iter().position(|hit| hit.jump == *target)
            && sw.selected != row
        {
            sw.selected = row;
            sw.reveal = true;
        }
        sw.selected = sw.selected.min(hits.len().saturating_sub(1));
        sw.target = hits.get(sw.selected).map(|hit| hit.jump.clone());
        let mut picked = None;
        let screen = ctx.content_rect();
        let width = (screen.width() - SPACE_6 * 2.0).min(560.0);
        let top = (screen.height() - 400.0).clamp(SPACE_2, 80.0);
        let grouped = self.sync.grouped();
        let modal = egui::Modal::new(egui::Id::unique("omacus-switcher"))
            .frame(design::dialog_pad(theme, Margin::same(SPACE_3 as i8)))
            .backdrop_color(design::backdrop(theme))
            .area(
                egui::Modal::default_area(egui::Id::unique("omacus-switcher-area"))
                    .anchor(Align2::CENTER_TOP, vec2(0.0, top)),
            )
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Find a page")
                            .size(TYPE_TITLE)
                            .color(theme.text()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if grouped {
                            let label = match sw.scope {
                                Some(SidePass::Vault) => self.sync.vault_name(),
                                Some(SidePass::Here) => "On this device",
                                _ => "All pages",
                            };
                            if design::quiet(ui, theme, label)
                                .on_hover_text("Change scope (Tab)")
                                .clicked()
                            {
                                sw.next_scope(true);
                            }
                        } else {
                            ui.label(RichText::new("On this device").color(theme.dim));
                        }
                    });
                });
                ui.add_space(SPACE_1);
                let mut shown = sw.query.clone();
                let field = ui.add(
                    TextEdit::singleline(&mut shown)
                        .interactive(false)
                        .hint_text("Title, folder, @handle or text…")
                        .font(FontId::proportional(TYPE_LABEL))
                        .text_color(theme.text())
                        .frame(design::field(theme))
                        .desired_width(f32::INFINITY),
                );
                if switcher_takes_focus() {
                    field.request_focus();
                }
                ui.add_space(SPACE_1);
                let height = (screen.bottom()
                    - top
                    - (ui.cursor().top() - ui.min_rect().top())
                    - SPACE_6
                    - SPACE_5)
                    .clamp(HIT + SPACE_4, 340.0);
                egui::ScrollArea::vertical()
                    .animated(false)
                    .max_height(height)
                    .show(ui, |ui| {
                        if hits.is_empty() {
                            ui.label(RichText::new("No matching page").color(theme.text()));
                            if !sw.query.is_empty()
                                && design::quiet(ui, theme, "Clear search").clicked()
                            {
                                sw.query.clear();
                                sw.selected = 0;
                                sw.target = None;
                            }
                        }
                        for (row, hit) in hits.iter().enumerate() {
                            let selected = row == sw.selected;
                            let (detail, snippet) =
                                hit.detail.split_once('\n').unwrap_or((&hit.detail, ""));
                            let extra = if snippet.is_empty() { 0.0 } else { SPACE_4 };
                            let (_, rect) = ui
                                .allocate_space(vec2(ui.available_width(), HIT + SPACE_4 + extra));
                            let resp =
                                ui.interact(rect, ui.scope_id().with(&hit.jump), Sense::click());
                            if selected && sw.reveal {
                                resp.scroll_to_me(None);
                                sw.reveal = false;
                            }
                            if !ui.is_rect_visible(rect) {
                                continue;
                            }
                            if selected || resp.hovered() || resp.has_focus() {
                                ui.painter().rect_filled(
                                    rect,
                                    design::radius_row(),
                                    if selected {
                                        theme.selection
                                    } else {
                                        theme.hover
                                    },
                                );
                            }
                            let left = rect.left() + SPACE_3;
                            let right = rect.right() - SPACE_3;
                            let w = if hit.badge.is_empty() { 0.0 } else { 72.0 };
                            for (line, text, y, size, color) in [
                                (
                                    0,
                                    hit.title.as_str(),
                                    if hit.detail.is_empty() { 0.0 } else { -SPACE_2 },
                                    TYPE_LABEL,
                                    theme.text(),
                                ),
                                (1, detail, SPACE_2, TYPE_CAPTION, theme.text_secondary()),
                                (2, snippet, SPACE_5, TYPE_BODY, theme.text()),
                            ] {
                                if text.is_empty() {
                                    continue;
                                }
                                let job = sidebar_label_job(
                                    text,
                                    FontId::proportional(size),
                                    color,
                                    right - left - if line == 0 { w } else { 0.0 },
                                );
                                let galley = ui.fonts_mut(|f| f.layout_job(job));
                                ui.painter().galley(
                                    pos2(
                                        left,
                                        rect.center().y + y - (galley.size().y + extra) / 2.0,
                                    ),
                                    galley,
                                    color,
                                );
                            }
                            ui.painter().text(
                                pos2(right, rect.center().y - SPACE_2 - extra / 2.0),
                                Align2::RIGHT_CENTER,
                                hit.badge,
                                FontId::proportional(TYPE_CAPTION),
                                theme.dim,
                            );
                            if resp.clicked() {
                                sw.selected = row;
                                sw.target = Some(hit.jump.clone());
                                picked = Some(hit.jump.clone());
                            }
                            resp.on_hover_text(&hit.detail);
                        }
                    });
                ui.add_space(SPACE_1);
                ui.label(
                    RichText::new(if hits.is_empty() {
                        "Try a different word or folder.    Esc to go back"
                    } else {
                        "↑ ↓  Move     Enter  Open     Shift+Enter  Preview     Esc  Back"
                    })
                    .size(TYPE_CAPTION)
                    .color(theme.dim),
                );
            });
        if let Some(jump) = picked {
            self.leave_switcher(&jump);
            self.follow(jump);
        } else if modal.should_close() {
            self.focus_editor = self.switcher.take().is_some_and(|s| s.refocus);
        }
    }
}
