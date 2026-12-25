use egui::{Color32, RichText, Ui};

use crate::plugins::runtime::{DiagnosticSeverity, PluginDiagnostic};

/// Persistent state for the bottom Diagnostics / Plugin Output panel.
#[derive(Debug, Default)]
pub struct DiagnosticsPanelState {
    pub open: bool,
    pub source_plugin: String,
    pub items: Vec<PluginDiagnostic>,
}

/// Actions emitted by the Diagnostics panel.
#[derive(Debug, Clone)]
pub enum DiagnosticsAction {
    JumpTo { line: u32, col: u32 },
    Clear,
    Close,
}

pub fn show_diagnostics_panel(
    state: &DiagnosticsPanelState,
    dark_mode: bool,
    ui: &mut Ui,
) -> Option<DiagnosticsAction> {
    let mut action = None;

    let err_color = Color32::from_rgb(235, 92, 88);
    let warn_color = Color32::from_rgb(235, 175, 55);
    let info_color = if dark_mode {
        Color32::from_rgb(115, 180, 245)
    } else {
        Color32::from_rgb(35, 105, 195)
    };

    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            let title = if state.source_plugin.is_empty() {
                format!("Diagnostics ({})", state.items.len())
            } else {
                format!(
                    "Diagnostics — {} ({})",
                    state.source_plugin,
                    state.items.len()
                )
            };
            ui.label(RichText::new(title).strong().size(12.5));
            ui.separator();
            if ui.small_button("Clear").clicked() {
                action = Some(DiagnosticsAction::Clear);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("×").on_hover_text("Close Diagnostics").clicked() {
                    action = Some(DiagnosticsAction::Close);
                }
            });
        });

        ui.separator();

        if state.items.is_empty() {
            ui.label(
                RichText::new("No diagnostics reported.")
                    .italics()
                    .size(12.0)
                    .color(ui.visuals().weak_text_color()),
            );
            return;
        }

        egui::ScrollArea::vertical()
            .id_salt("notepadrs_diagnostics_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for item in &state.items {
                    let (badge_color, glyph) = match item.severity {
                        DiagnosticSeverity::Error => (err_color, "✖"),
                        DiagnosticSeverity::Warning => (warn_color, "▲"),
                        DiagnosticSeverity::Info => (info_color, "ℹ"),
                    };
                    let clicked = ui
                        .horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("{} {:<5}", glyph, item.severity.label()))
                                    .monospace()
                                    .size(11.5)
                                    .strong()
                                    .color(badge_color),
                            );
                            let loc = format!("Ln {}, Col {}:", item.line, item.col);
                            let btn = ui.add(
                                egui::Button::new(
                                    RichText::new(format!("{loc}  {}", item.message))
                                        .monospace()
                                        .size(12.0),
                                )
                                .frame(false)
                                .wrap_mode(egui::TextWrapMode::Truncate),
                            );
                            btn.clicked()
                        })
                        .inner;
                    if clicked {
                        action = Some(DiagnosticsAction::JumpTo {
                            line: item.line,
                            col: item.col,
                        });
                    }
                }
            });
    });

    action
}
