use egui::{Color32, Key, RichText, Ui};

use crate::search::{SearchOptions, SearchResult};

/// State for the docked Find & Replace panel.
#[derive(Debug, Default)]
pub struct FindPanelState {
    pub open: bool,
    pub show_replace: bool,
    pub options: SearchOptions,
    pub result: SearchResult,
    pub active_match: Option<usize>,
    pub request_focus_query: bool,
    pub dirty: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindAction {
    QueryChanged,
    FindNext,
    FindPrev,
    ReplaceCurrent,
    ReplaceAll,
    Close,
}

pub fn show_find_bar(state: &mut FindPanelState, ui: &mut Ui) -> Option<FindAction> {
    if !state.open {
        return None;
    }

    let mut action = None;

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;

        // Top row: Find input + navigation + toggles
        ui.horizontal(|ui| {
            let toggle_glyph = if state.show_replace { "▾" } else { "▸" };
            if ui
                .button(toggle_glyph)
                .on_hover_text("Toggle Replace")
                .clicked()
            {
                state.show_replace = !state.show_replace;
            }

            let find_edit = ui.add(
                egui::TextEdit::singleline(&mut state.options.query)
                    .hint_text("Find...")
                    .desired_width(240.0),
            );
            if state.request_focus_query {
                find_edit.request_focus();
                state.request_focus_query = false;
            }
            if find_edit.changed() {
                action = Some(FindAction::QueryChanged);
            }
            if find_edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                let shift = ui.input(|i| i.modifiers.shift);
                action = Some(if shift {
                    FindAction::FindPrev
                } else {
                    FindAction::FindNext
                });
                find_edit.request_focus();
            }

            // Option toggles
            if ui
                .selectable_label(state.options.case_sensitive, "Aa")
                .on_hover_text("Match Case")
                .clicked()
            {
                state.options.case_sensitive = !state.options.case_sensitive;
                action = Some(FindAction::QueryChanged);
            }
            if ui
                .selectable_label(state.options.whole_word, "\\b")
                .on_hover_text("Match Whole Word")
                .clicked()
            {
                state.options.whole_word = !state.options.whole_word;
                action = Some(FindAction::QueryChanged);
            }
            if ui
                .selectable_label(state.options.use_regex, ".*")
                .on_hover_text("Regular Expression")
                .clicked()
            {
                state.options.use_regex = !state.options.use_regex;
                action = Some(FindAction::QueryChanged);
            }
            if ui
                .selectable_label(state.options.wrap_around, "↻")
                .on_hover_text("Wrap Around")
                .clicked()
            {
                state.options.wrap_around = !state.options.wrap_around;
            }

            ui.separator();

            if ui
                .button("Prev")
                .on_hover_text("Previous Match (Shift+F3)")
                .clicked()
            {
                action = Some(FindAction::FindPrev);
            }
            if ui
                .button("Next")
                .on_hover_text("Next Match (F3)")
                .clicked()
            {
                action = Some(FindAction::FindNext);
            }

            // Match counter or regex error display
            if let Some(err) = &state.result.error {
                ui.label(
                    RichText::new("Invalid regex")
                        .color(Color32::from_rgb(235, 95, 90))
                        .size(12.0),
                )
                .on_hover_text(err);
            } else if !state.options.query.is_empty() {
                let total = state.result.matches.len();
                let label = if total == 0 {
                    "No results".to_owned()
                } else if let Some(active) = state.active_match {
                    format!("{} / {}", active + 1, total)
                } else {
                    format!("{total} found")
                };
                let color = if total == 0 {
                    Color32::from_rgb(225, 130, 90)
                } else {
                    ui.visuals().weak_text_color()
                };
                ui.label(RichText::new(label).color(color).size(12.0));
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button("×")
                    .on_hover_text("Close Find Bar (Esc)")
                    .clicked()
                {
                    action = Some(FindAction::Close);
                }
            });
        });

        // Second row: Replace input + actions
        if state.show_replace {
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                let replace_edit = ui.add(
                    egui::TextEdit::singleline(&mut state.options.replace_with)
                        .hint_text("Replace with...")
                        .desired_width(240.0),
                );
                if replace_edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    action = Some(FindAction::ReplaceCurrent);
                    replace_edit.request_focus();
                }

                if ui.button("Replace").clicked() {
                    action = Some(FindAction::ReplaceCurrent);
                }
                if ui.button("Replace All").clicked() {
                    action = Some(FindAction::ReplaceAll);
                }
            });
        }
    });

    action
}
