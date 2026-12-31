use super::*;
use egui::{RichText, ScrollArea};
use preview::Action;
use theme::token::*;

pub(super) struct Output {
    pub id: String,
    pub text: String,
    pub results: Option<Vec<LineResult>>,
    link: bool,
    sources: Vec<String>,
}

fn caption(ui: &mut egui::Ui, theme: &Theme, text: impl Into<String>) {
    ui.label(
        RichText::new(text)
            .size(TYPE_BODY)
            .color(theme.text_secondary()),
    );
}

pub(super) fn decision(ui: &mut egui::Ui, theme: &Theme, confirm: egui::Response) -> (bool, bool) {
    let cancel = design::quiet(ui, theme, "Cancel");
    let tab = ui.input(|i| i.key_pressed(Key::Tab));
    if tab && cancel.has_focus() {
        confirm.request_focus();
    } else if tab || (!confirm.has_focus() && !cancel.has_focus()) {
        cancel.request_focus();
    }
    for response in [&confirm, &cancel] {
        focus_ring(ui, theme, response);
    }
    (!tab && confirm.clicked(), !tab && cancel.clicked())
}

pub(super) fn focus_ring(ui: &egui::Ui, theme: &Theme, response: &egui::Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            CornerRadius::same(RADIUS_MD),
            egui::Stroke::new(1.5, theme.accent),
            egui::StrokeKind::Outside,
        );
    }
}

pub(super) fn button(ui: &mut egui::Ui, theme: &Theme, label: &str, primary: bool) -> bool {
    let response = if primary {
        design::primary(ui, theme, label)
    } else {
        design::quiet(ui, theme, label)
    };
    focus_ring(ui, theme, &response);
    response.clicked()
}

impl OmacusApp {
    fn sources(&self, text: &str) -> Vec<String> {
        let mut seen = HashSet::new();
        engine::xref::referenced_handles(text)
            .filter(|handle| seen.insert(handle.clone()))
            .map(|handle| {
                let mut matches = self
                    .store
                    .sheets
                    .iter()
                    .filter(|s| s.handle.eq_ignore_ascii_case(&handle));
                let label = match (matches.next(), matches.next()) {
                    (_, Some(_)) => "Multiple matches".into(),
                    (Some(s), _) if self.store.concealed(&s.id) => "Locked page".into(),
                    (Some(s), _) => format!("{} · {}", s.title(), self.location(&s.id)),
                    _ if self
                        .trash
                        .iter()
                        .any(|t| t.handle.eq_ignore_ascii_case(&handle)) =>
                    {
                        "Recently deleted".into()
                    }
                    _ => "Missing on this device".into(),
                };
                format!("@{handle}  ·  {label}")
            })
            .collect()
    }

    pub(super) fn open_output(&mut self, i: usize, link: bool) {
        if i >= self.store.sheets.len() || self.refuse_locked(i) {
            self.close_review();
            return;
        }
        self.refresh_trash(false);
        let sheet = &self.store.sheets[i];
        let sources = self.sources(&sheet.text);
        self.copy = None;
        let results =
            if i == self.store.active && self.results_exact && self.results_text == sheet.text {
                Some(self.results.clone())
            } else {
                let pages = if sources.is_empty() {
                    vec![]
                } else {
                    self.page_catalog(false)
                };
                self.copier
                    .request_with(&sheet.id, &sheet.handle, &sheet.text, &pages);
                None
            };
        self.page_preview = Some(Output {
            id: sheet.id.clone(),
            text: sheet.text.clone(),
            results,
            link,
            sources,
        });
        self.popup = None;
        self.focus_editor = false;
        self.ctx.request_repaint();
    }

    pub(super) fn check_output(&mut self) {
        if let Some(output) = &self.page_preview
            && (!self.store.sheets.iter().any(|s| {
                s.id == output.id && s.text == output.text && !self.store.concealed(&s.id)
            }) || (!output.sources.is_empty() && self.sources(&output.text) != output.sources))
        {
            self.pending_export = None;
            self.close_review();
            self.toast = Some(Toast::info("The page changed. Open Preview again."));
        }
    }

    pub(super) fn close_review(&mut self) {
        self.page_preview = None;
        self.preview = None;
        self.switcher = self.return_search.take();
        if let Some(sw) = &mut self.switcher {
            sw.reveal = true;
            sw.refocus = true;
        }
        self.focus_editor = self.switcher.is_none();
        self.ctx.request_repaint();
    }

    pub(super) fn review_shortcuts(&mut self, ctx: &egui::Context) -> bool {
        let question = self.trash_purge.is_some()
            || self.pending_export.is_some()
            || self.conflict.as_ref().is_some_and(|c| !c.deferred)
            || self.review_incoming();
        if !question && self.preview.is_none() && self.page_preview.is_none() {
            return false;
        }
        if ctx.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::Q) || i.consume_key(Modifiers::COMMAND, Key::W)
        }) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return true;
        }
        if question {
            if self.trash_purge.is_some() || self.pending_export.is_some() || self.review_incoming()
            {
                ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            }
            ctx.input_mut(|i| {
                i.events.retain(|e| {
                    !matches!(
                        e,
                        egui::Event::Key {
                            key: Key::Space | Key::Enter,
                            repeat: true,
                            ..
                        }
                    )
                })
            });
            return true;
        }
        let cmd = Modifiers::COMMAND;
        let shift = cmd | Modifiers::SHIFT;
        if ctx.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::Escape)
                || (self.page_preview.is_some() && i.consume_key(cmd, Key::P))
        }) {
            ctx.input_mut(|i| i.events.retain(|e| !page_key_event(e)));
            self.close_review();
        } else if let Some(output) = &mut self.page_preview {
            if ctx.input_mut(|i| i.consume_key(shift, Key::L)) {
                output.link = true;
            } else if ctx.input_mut(|i| i.consume_key(shift, Key::S)) {
                self.output_action(Action::Snapshot);
            } else if ctx.input_mut(|i| i.consume_key(shift, Key::M)) {
                self.output_action(Action::Markdown);
            }
        }
        true
    }

    pub(super) fn show_page_preview(&mut self, ui: &mut egui::Ui) {
        let Some(output) = self.page_preview.as_ref() else {
            return;
        };
        let Some(index) = self.store.idx(&output.id) else {
            return;
        };
        let location = format!(
            "@{}   ·   {}",
            self.store.sheets[index].handle,
            self.location(&output.id)
        );
        let theme = &self.theme;
        let column = !self.inline_answers_for(&output.id);
        let output = self.page_preview.as_mut().unwrap();
        let mut action = None;
        let back = if self.return_search.is_some() {
            "Back to search"
        } else if index == self.store.active {
            "Edit"
        } else {
            "Back"
        };
        ui.horizontal(|ui| {
            if button(ui, theme, back, false) {
                action = Some(Action::Close);
            }
            if ui.available_width() >= 320.0 {
                ui.label(RichText::new("Preview & share").size(TYPE_TITLE));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(output.results.is_some(), |ui| {
                    if button(ui, theme, "Export PDF", false) {
                        action = Some(Action::Export);
                    }
                    if button(ui, theme, "Print", false) {
                        action = Some(Action::Print);
                    }
                });
            });
        });
        ui.add_space(SPACE_2);
        ui.separator();
        ui.add_space(SPACE_2);
        let wide = ui.available_width() >= 740.0;
        let document = |ui: &mut egui::Ui, output: &Output| {
            caption(ui, theme, location);
            ui.add_space(SPACE_2);
            if output.link {
                ui.label(RichText::new(&output.text).monospace().size(TYPE_LABEL));
                None
            } else {
                preview::document(
                    ui,
                    theme,
                    &output.text,
                    output.results.as_deref().unwrap_or_default(),
                    column,
                )
            }
        };
        ui.push_id(output.id.clone(), |ui| {
            if wide {
                let width = ui.available_width();
                let share_width = 280.0;
                let measure = (width - share_width - GAP).min(680.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(((width - measure - share_width - GAP) / 2.0).max(0.0));
                    ui.vertical(|ui| {
                        ui.set_width(measure);
                        ScrollArea::vertical()
                            .id_salt(("document", output.link))
                            .show(ui, |ui| {
                                if let Some(a) = document(ui, output) {
                                    action = Some(a);
                                }
                            });
                    });
                    ui.add_space(GAP);
                    ui.vertical(|ui| {
                        ui.set_width(share_width);
                        ScrollArea::vertical().id_salt("share").show(ui, |ui| {
                            if let Some(a) = output.share_options(ui, theme) {
                                action = Some(a);
                            }
                        });
                    });
                });
            } else {
                ScrollArea::vertical().show(ui, |ui| {
                    if let Some(a) = document(ui, output) {
                        action = Some(a);
                    }
                    ui.add_space(SPACE_4);
                    if let Some(a) = output.share_options(ui, theme) {
                        action = Some(a);
                    }
                });
            }
        });
        if let Some(action) = action {
            self.output_action(action);
        }
    }

    fn output_action(&mut self, action: Action) {
        let Some(output) = &self.page_preview else {
            return;
        };
        let text = &output.text;
        let title = heading_of(text);
        match action {
            Action::Close => self.close_review(),
            Action::Copy(value) => self.toast = Some(Toast::info(format!("Copied {value}"))),
            Action::Link => {
                let link = engine::share::link(text);
                let note = match link.len() {
                    n if n > 8000 => " Some apps may cut it off.",
                    n if n > 2000 => " Email or SMS may cut it off.",
                    _ => "",
                };
                self.toast = Some(Toast::info(format!(
                    "Copied editable link for “{title}” ({} characters).{note}",
                    link.len()
                )));
                self.ctx.copy_text(link);
            }
            _ => {
                let Some(results) = &output.results else {
                    return;
                };
                match action {
                    Action::Print => {
                        self.toast = Some(
                            match pdf::print_preview(
                                &title,
                                &preview::blocks(text, results),
                                !self.inline_answers_for(&output.id),
                            ) {
                                Ok(_) => Toast::info(format!("Opened “{title}” to print")),
                                Err(e) => Toast::error(e),
                            },
                        );
                    }
                    Action::Export => self.begin_export(
                        &title,
                        preview::blocks(text, results),
                        !self.inline_answers_for(&output.id),
                    ),
                    Action::Markdown | Action::Snapshot => {
                        let (body, label) = if matches!(action, Action::Markdown) {
                            (
                                preview::snapshot(text, results, engine::markdown_table),
                                "as a Markdown table",
                            )
                        } else {
                            (
                                preview::snapshot(text, results, engine::with_answers),
                                "with answers",
                            )
                        };
                        self.ctx.copy_text(body);
                        self.toast = Some(Toast::info(format!("Copied “{title}” {label}")));
                    }
                    _ => unreachable!(),
                }
            }
        }
    }

    pub(super) fn preview_sheet(&mut self, ui: &mut egui::Ui, item: &Trashed) {
        let theme = &self.theme;
        let mut restore = false;
        let mut back = false;
        ui.horizontal(|ui| {
            back = button(ui, theme, "Back", false);
            ui.label(RichText::new("Recently deleted").size(TYPE_TITLE));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                restore = button(ui, theme, "Restore", true);
            });
        });
        ui.add_space(SPACE_2);
        ui.separator();
        ui.horizontal_top(|ui| {
            if ui.available_width() >= 680.0 {
                ui.vertical(|ui| {
                    ui.set_width(220.0);
                    ui.add_space(SPACE_3);
                    ScrollArea::vertical()
                        .id_salt("deleted-list")
                        .show(ui, |ui| {
                            for page in &self.trash {
                                if self.return_search.is_none()
                                    && !self
                                        .side_scope
                                        .includes(self.sync.grouped(), self.sync.in_set(&page.id))
                                {
                                    continue;
                                }
                                let label = if page.locked {
                                    page.title.clone()
                                } else {
                                    format!("{}\n@{}", page.title, page.handle)
                                };
                                let row = ui
                                    .push_id(&page.id, |ui| {
                                        ui.add(
                                            egui::Button::selectable(item.id == page.id, label)
                                                .min_size(vec2(ui.available_width(), HIT + SPACE_3))
                                                .wrap(),
                                        )
                                    })
                                    .inner;
                                focus_ring(ui, theme, &row);
                                if row.clicked() {
                                    self.preview = Some(page.id.clone());
                                }
                            }
                        });
                });
                ui.add_space(SPACE_5);
            }
            ui.vertical(|ui| {
                ui.set_width(ui.available_width().min(680.0));
                ScrollArea::vertical()
                    .id_salt(("recovery", &item.id))
                    .show(ui, |ui| {
                        ui.add_space(SPACE_3);
                        caption(
                            ui,
                            theme,
                            if item.locked {
                                "Read-only".into()
                            } else {
                                format!("@{}   ·   Read-only", item.handle)
                            },
                        );
                        ui.add_space(SPACE_2);
                        if item.locked {
                            ui.label("Restore this locked page and enter the password to read it.");
                        } else {
                            let (heading, body) =
                                item.text.split_once('\n').unwrap_or((&item.text, ""));
                            ui.label(RichText::new(heading).monospace().size(TYPE_DISPLAY));
                            ui.add_space(SPACE_2);
                            ui.label(RichText::new(body).monospace().size(TYPE_TITLE));
                        }
                        ui.add_space(SPACE_5);
                        ui.separator();
                        let remove = ui.add(
                            egui::Button::new(
                                RichText::new("Delete forever…")
                                    .size(TYPE_BODY)
                                    .color(theme.danger()),
                            )
                            .min_size(vec2(HIT, HIT))
                            .frame(false),
                        );
                        focus_ring(ui, theme, &remove);
                        if remove.clicked() {
                            self.trash_purge = Some(TrashPurge::Page(item.id.clone()));
                        }
                    });
            });
        });
        if restore {
            self.restore_trashed(&item.id);
        } else if back {
            self.close_review();
        }
    }

    fn review_incoming(&self) -> bool {
        !self.incoming.is_empty()
            && self.preview.is_none()
            && self.page_preview.is_none()
            && self.switcher.is_none()
            && self.help.is_none()
            && self.pending_delete.is_none()
            && self.trash_purge.is_none()
            && self.lock_ask.is_none()
            && !self.naming()
            && self.conflict.as_ref().is_none_or(|c| c.deferred)
    }

    pub(super) fn show_incoming(&mut self, ctx: &egui::Context) {
        if !self.review_incoming() {
            return;
        }
        let text = self.incoming.front().unwrap();
        let theme = &self.theme;
        let sources = self.sources(text);
        if !sources.is_empty() {
            let mut choice = (false, false);
            let modal = egui::Modal::new(egui::Id::unique("linked-import"))
                .frame(design::dialog(theme)).backdrop_color(design::backdrop(theme))
                .show(ctx, |ui| {
                    ui.set_width(420.0_f32.min(ctx.content_rect().width() - SPACE_6 * 2.0));
                    ScrollArea::vertical().max_height(ctx.content_rect().height() - 100.0).show(ui, |ui| {
                        ui.label(RichText::new(format!("Open “{}”?", heading_of(text))).size(TYPE_TITLE));
                        caption(ui, theme, "This link contains formulas, not their source pages. It will use matching pages here, even if they are unrelated. Missing sources can change the answers.");
                        ui.add_space(SPACE_2);
                        for source in sources { ui.label(source); }
                        ui.add_space(SPACE_3);
                        ui.label(RichText::new(text).monospace());
                    });
                    ui.add_space(SPACE_2);
                    ui.horizontal(|ui| {
                        let open = design::primary(ui, theme, "Use local matches");
                        choice = decision(ui, theme, open);
                    });
                });
            if modal.should_close() || choice.1 {
                self.incoming.pop_front();
                self.focus_editor = true;
                return;
            }
            if !choice.0 {
                return;
            }
        }
        let text = self.incoming.pop_front().unwrap();
        if self.store.open(&text) {
            self.toast = Some(Toast::info("Opened the shared page"));
        } else if self.store.current().text == text {
            self.toast = Some(Toast::info("You already have this page; switched to it"));
        } else {
            self.toast = Some(Toast::info("Unlock the folder before opening this page."));
        }
        self.sheet_switched();
    }
}

impl Output {
    fn share_options(&mut self, ui: &mut egui::Ui, theme: &Theme) -> Option<Action> {
        let mut action = None;
        Frame::NONE.fill(theme.surface()).inner_margin(Margin::same(SPACE_4 as i8))
            .corner_radius(CornerRadius::same(RADIUS_LG)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = SPACE_2;
                ui.label(RichText::new("Share this page").size(TYPE_TITLE));
                ui.spacing_mut().interact_size.y = HIT;
                let snapshot = ui.selectable_value(&mut self.link, false, "Snapshot with answers");
                focus_ring(ui, theme, &snapshot);
                let link = ui.selectable_value(&mut self.link, true, "Editable link");
                focus_ring(ui, theme, &link);
                caption(ui, theme, if self.link {
                    "Anyone with the link can edit a copy of the page text. Edits won’t change your page. Print and PDF still include answers."
                } else {
                    "Copy plain text with formulas and their current answers. The numbers won’t update."
                });
                if !self.sources.is_empty() {
                    ui.separator();
                    ui.label(RichText::new("Linked pages").size(TYPE_LABEL));
                    for source in &self.sources { caption(ui, theme, source); }
                    caption(ui, theme, if self.link {
                        "Only the references travel. Missing or unrelated pages with the same handle can change the answers."
                    } else {
                        "The text includes handles and calculated values, not the source pages or access to them."
                    });
                }
                if self.link {
                    if button(ui, theme, "Copy editable link", true) { action = Some(Action::Link); }
                } else if self.results.is_some() {
                    if button(ui, theme, "Copy with answers", true) { action = Some(Action::Snapshot); }
                    if button(ui, theme, "Copy as Markdown table", false) { action = Some(Action::Markdown); }
                } else {
                    caption(ui, theme, "Calculating answers…");
                }
            });
        action
    }
}
