use egui::{RichText, Ui};

use crate::document::{Document, LineEnding, TextEncoding};

/// Actions triggered by clicking interactive indicators on the Notepad++-style status bar.
#[derive(Debug, Clone)]
pub enum StatusAction {
    SetLineEnding(LineEnding),
    SetEncoding(TextEncoding),
    SetLanguage(String),
    ToggleSidebar,
    ToggleSplitView,
    ToggleMarkdownPreview,
    ResetZoom,
    SetUiScale(f32),
    OpenHelp,
}

#[allow(clippy::too_many_arguments)]
pub fn show_status_bar(
    doc: &Document,
    languages: &[String],
    font_size: f32,
    ui_scale: f32,
    show_sidebar: bool,
    split_view: bool,
    markdown_preview: bool,
    notice: Option<&str>,
    ui: &mut Ui,
) -> Option<StatusAction> {
    let mut action = None;
    let stats = doc.stats();
    let zoom_pct = ((font_size / 14.0) * 100.0).round() as u32;
    let ui_scale_pct = (ui_scale * 100.0).round() as u32;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;

        // Left: quick layout toggles + clickable Language selector + transient notice
        if ui
            .selectable_label(show_sidebar, RichText::new("Sidebar").size(11.5))
            .on_hover_text(
                "Toggle Notes Explorer (Ctrl+B) — browse open scratchpads & a workspace folder",
            )
            .clicked()
        {
            action = Some(StatusAction::ToggleSidebar);
        }
        if ui
            .selectable_label(split_view, RichText::new("Split").size(11.5))
            .on_hover_text("Toggle Split View (Ctrl+\\) — edit two documents side by side")
            .clicked()
        {
            action = Some(StatusAction::ToggleSplitView);
        }
        if ui
            .selectable_label(markdown_preview, RichText::new("Preview").size(11.5))
            .on_hover_text(
                "Toggle Live Markdown Preview (Ctrl+Shift+M) — rendered GFM with clickable checkboxes",
            )
            .clicked()
        {
            action = Some(StatusAction::ToggleMarkdownPreview);
        }

        ui.separator();

        ui.menu_button(RichText::new(&doc.language).size(12.0), |ui| {
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    for lang in languages {
                        if ui.selectable_label(doc.language == *lang, lang).clicked() {
                            action = Some(StatusAction::SetLanguage(lang.clone()));
                            ui.close();
                        }
                    }
                });
        })
        .response
        .on_hover_text("Syntax highlighting language for the active tab (click to change)");

        if let Some(msg) = notice {
            ui.separator();
            ui.label(
                RichText::new(msg)
                    .size(12.0)
                    .color(ui.visuals().hyperlink_color),
            );
        }

        // Right-aligned classic Notepad++ metrics & clickable mode indicators
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;

            if ui
                .add(egui::Button::new(RichText::new("?").strong().size(12.0)).frame(false))
                .on_hover_text("Help & Quick Guide (F1) — feature overview & keyboard shortcuts")
                .clicked()
            {
                action = Some(StatusAction::OpenHelp);
            }

            ui.separator();

            ui.menu_button(RichText::new(format!("UI {ui_scale_pct}%")).size(12.0), |ui| {
                for &preset in &[0.85f32, 1.0, 1.15, 1.25, 1.5, 1.75, 2.0] {
                    let pct = (preset * 100.0).round() as u32;
                    let is_sel = ui_scale_pct == pct;
                    if ui.selectable_label(is_sel, format!("{pct}%")).clicked() {
                        action = Some(StatusAction::SetUiScale(preset));
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("Global UI Scale (Ctrl+Shift+= / - / 0) — click to pick a preset");

            ui.separator();

            if ui
                .add(
                    egui::Button::new(RichText::new(format!("{zoom_pct}%")).size(12.0))
                        .frame(false),
                )
                .on_hover_text("Editor font zoom — click to reset to 100% (Ctrl+0)")
                .clicked()
            {
                action = Some(StatusAction::ResetZoom);
            }

            ui.separator();

            ui.menu_button(RichText::new(doc.encoding.label()).size(12.0), |ui| {
                for &enc in TextEncoding::all() {
                    if ui
                        .selectable_label(doc.encoding == enc, enc.label())
                        .clicked()
                    {
                        action = Some(StatusAction::SetEncoding(enc));
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("Character encoding for saving this file (click to change)");

            ui.separator();

            ui.menu_button(RichText::new(doc.line_ending.label()).size(12.0), |ui| {
                for &le in LineEnding::all() {
                    if ui
                        .selectable_label(doc.line_ending == le, le.label())
                        .clicked()
                    {
                        action = Some(StatusAction::SetLineEnding(le));
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("Line ending style (LF / CRLF / CR) — click to convert");

            ui.separator();

            let cursor_text = if stats.selected_chars > 0 {
                format!(
                    "Ln : {}   Col : {}   Sel : {} | {}",
                    stats.cursor_line, stats.cursor_col, stats.selected_chars, stats.selected_lines
                )
            } else {
                format!("Ln : {}   Col : {}", stats.cursor_line, stats.cursor_col)
            };
            ui.label(RichText::new(cursor_text).size(12.0));

            ui.separator();

            ui.label(
                RichText::new(format!(
                    "length : {}   lines : {}   words : {}",
                    stats.byte_length, stats.line_count, stats.word_count
                ))
                .size(12.0),
            );
        });
    });

    action
}
