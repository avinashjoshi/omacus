use super::*;
use egui::{RichText, ScrollArea};
use omacus_doc::LineConflict;
use theme::token::*;

struct Comparison {
    line: usize,
    original: String,
    alternative: String,
    calculators: [Calculator; 2],
    answers: [Option<Vec<LineResult>>; 2],
}

pub(super) struct ConflictReview {
    change: LineConflict,
    pub deferred: bool,
    choice: Option<bool>,
    comparison: Option<Comparison>,
}

fn sealed(change: &LineConflict) -> bool {
    change.line_id == "body"
        || engine::lock::is_envelope(&change.ours)
        || engine::lock::is_envelope(&change.theirs)
}

fn alternate(text: &str, change: &LineConflict) -> Option<(usize, String)> {
    let mut lines: Vec<_> = text.split('\n').collect();
    let mut positions = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| **line == change.ours);
    let (line, _) = positions.next()?;
    if positions.next().is_some() {
        return None;
    }
    lines[line] = &change.theirs;
    Some((line, lines.join("\n")))
}

impl OmacusApp {
    fn compare(&self, change: &LineConflict) -> Option<Comparison> {
        let sheet = &self.store.sheets[self.store.idx(&change.page_id)?];
        if sealed(change) || self.store.page_lock(&sheet.id).is_some() {
            return None;
        }
        let (line, alternative) = alternate(&sheet.text, change)?;
        let pages = self.page_catalog(false);
        let calculators = [&sheet.text, &alternative].map(|text| {
            let repaint = self.ctx.clone();
            let calc = Calculator::new(
                Engine::new(self.rates.table()).with_clock(engine::monotonic_ms),
                move || repaint.request_repaint(),
            );
            calc.request_with(&sheet.id, &sheet.handle, text, &pages);
            calc
        });
        Some(Comparison {
            line,
            original: sheet.text.clone(),
            alternative,
            calculators,
            answers: [None, None],
        })
    }

    pub(super) fn prepare_conflict(&mut self) {
        if self.page_preview.is_some()
            || self.preview.is_some()
            || self.help.is_some()
            || self.switcher.is_some()
            || self.pending_delete.is_some()
            || self.trash_purge.is_some()
            || self.pending_export.is_some()
            || self.lock_ask.is_some()
            || self.naming()
        {
            return;
        }
        let Some(change) = self.store.line_conflicts().into_iter().next() else {
            self.conflict = None;
            return;
        };
        if self.conflict.as_ref().is_some_and(|review| {
            review.change == change
                && review.comparison.as_ref().is_none_or(|pair| {
                    self.store
                        .idx(&change.page_id)
                        .is_some_and(|i| self.store.sheets[i].text == pair.original)
                })
        }) {
            return;
        }
        self.popup = None;
        self.conflict = Some(ConflictReview {
            comparison: self.compare(&change),
            change,
            deferred: false,
            choice: None,
        });
    }

    pub(super) fn pending_review(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(review) = &mut self.conflict else {
            return false;
        };
        let page = &self.store.sheets[self.store.active];
        let current = review.change.page_id == page.id;
        if review.deferred {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Changes awaiting review").color(self.theme.text()));
                if page_review::button(ui, &self.theme, "Review changes", false) {
                    review.deferred = false;
                }
            });
        }
        if current && !self.store.concealed(&page.id) && !sealed(&review.change) {
            ScrollArea::vertical()
                .id_salt("pending-page")
                .show(ui, |ui| {
                    ui.label(RichText::new(&page.text).monospace().size(TYPE_TITLE));
                });
        }
        current
    }

    pub(super) fn show_pick(&mut self, ctx: &egui::Context) {
        let Some(review) = &self.conflict else { return };
        if review.deferred {
            return;
        }
        let change = review.change.clone();
        let sheet = self
            .store
            .idx(&change.page_id)
            .map(|i| &self.store.sheets[i]);
        let locked = sealed(&change) || sheet.is_none_or(|s| self.store.page_lock(&s.id).is_some());
        let title = if locked {
            crate::sheets::LOCKED_TITLE.into()
        } else {
            sheet.unwrap().title()
        };
        let location = self.location(&change.page_id);
        let review = self.conflict.as_mut().unwrap();
        let theme = &self.theme;
        let mut later = false;
        let mut save = false;
        let mut both = false;
        let comparison = review.comparison.as_mut().filter(|_| !locked);
        let can_copy = comparison.is_some()
            && self
                .store
                .line_conflicts()
                .iter()
                .filter(|c| c.page_id == change.page_id)
                .count()
                == 1;
        let mut alternatives = [String::new(), String::new()];
        let mut context = String::new();
        if let Some(pair) = comparison {
            let lines: Vec<_> = sheet.unwrap().text.split('\n').collect();
            if pair.line > 0
                && let Some(line) = lines.get(pair.line - 1)
            {
                context = format!(
                    "Line {}  ·  after “{}”",
                    pair.line + 1,
                    line.chars().take(64).collect::<String>()
                );
            }
            for (i, calc) in pair.calculators.iter().enumerate() {
                if let Some(done) = calc.take().filter(|d| d.complete) {
                    pair.answers[i] = Some(done.results);
                }
            }
            if let [Some(a), Some(b)] = &pair.answers {
                let difference = a.iter().zip(b).enumerate().rev().find(|(i, (a, b))| {
                    *i >= pair.line
                        && a.display != b.display
                        && !a.display.is_empty()
                        && !b.display.is_empty()
                });
                if let Some((n, (a, b))) = difference {
                    for (i, result) in [a, b].iter().enumerate() {
                        let label = if n == pair.line {
                            "Answer"
                        } else {
                            lines.get(n).copied().unwrap_or("Answer")
                        };
                        alternatives[i] = format!("{label}   →   {}", result.display);
                    }
                }
            }
        }
        let dialog = egui::Id::unique(("omacus-pick", &change.page_id, &change.line_id));
        let modal = egui::Modal::new(dialog)
            .frame(design::dialog(theme)).backdrop_color(design::backdrop(theme))
            .show(ctx, |ui| {
                ui.set_width(500.0_f32.min(ctx.content_rect().width() - SPACE_6 * 2.0));
                ui.label(RichText::new(format!("Review changes to “{title}”")).size(TYPE_TITLE));
                ui.add_space(SPACE_1);
                ScrollArea::vertical().max_height((ctx.content_rect().height() - 140.0).max(HIT)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let mut caption = location;
                    if !locked { caption.push_str(&format!("   ·   @{}", sheet.unwrap().handle)); }
                    ui.label(RichText::new(caption).color(theme.dim));
                    ui.add_space(SPACE_2);
                    ui.label(if locked { "Saving replaces the whole locked page with the selected copy." }
                        else { "The same line changed twice. Saving keeps only the selected line." });
                    if !context.is_empty() { ui.label(RichText::new(context).color(theme.dim)); }
                    ui.add_space(SPACE_2);
                    for (i,(label, line)) in [("This copy", &change.ours),("The other copy", &change.theirs)].iter().enumerate() {
                        let mut text = label.to_string();
                        if !locked {
                            text.push_str(&format!("\n{line}"));
                            if !alternatives[i].is_empty() { text.push_str(&format!("\n{}", alternatives[i])); }
                        }
                        let selected = review.choice == Some(i == 1);
                        let choice = egui::Button::new(RichText::new(text).size(TYPE_LABEL).color(theme.text()))
                            .min_size(vec2(ui.available_width(), HIT)).wrap()
                            .fill(if selected { theme.selection } else { theme.background })
                            .stroke(egui::Stroke::new(1.0, if selected {theme.accent} else {theme.border()}));
                        let response = ui.add(choice);
                        page_review::focus_ring(ui, theme, &response);
                        if response.clicked() { review.choice = Some(i == 1); }
                    }
                    if can_copy {
                        ui.add_space(SPACE_2);
                        let note = "Keep both saves the other version as a separate page with a new handle.";
                        ui.label(RichText::new(note).color(theme.dim));
                    }
                });
                ui.add_space(SPACE_3);
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled_ui(review.choice.is_some(), |ui| {
                        save = page_review::button(ui, theme, "Save choice", true);
                    });
                    if can_copy { both = page_review::button(ui, theme, "Keep both", false); }
                    let defer = design::quiet(ui, theme, "Decide later");
                    if ctx.memory(|m| m.focused().is_none()) { defer.request_focus(); }
                    page_review::focus_ring(ui, theme, &defer);
                    later = defer.clicked();
                });
            });
        if later || modal.should_close() {
            review.deferred = true;
            review.choice = None;
            self.focus_editor = true;
        } else if save || both {
            let other = !both && review.choice == Some(true);
            if both {
                let alternate = &review.comparison.as_ref().unwrap().alternative;
                let active = self.store.sheets[self.store.active].id.clone();
                let folder = self.store.folder_of(&change.page_id);
                if !self.store.new_sheet_in(folder.as_deref(), alternate) {
                    return;
                }
                let copy = self.store.current().id.clone();
                if self.sync.grouped() {
                    self.sync
                        .set_in_set(&copy, self.sync.in_set(&change.page_id));
                }
                self.store.select(self.store.idx(&active).unwrap());
                if let Err(e) = self.store.save() {
                    self.toast = Some(Toast::error(format!(
                        "Couldn’t save the separate page: {e}"
                    )));
                    return;
                }
            }
            if self
                .store
                .pick_line(&change.page_id, &change.line_id, other)
            {
                self.conflict = None;
                self.focus_editor = true;
                self.save();
                self.evaluate();
            } else {
                self.toast = Some(Toast::error("The page changed. Review it again.".into()));
            }
        }
    }
}
