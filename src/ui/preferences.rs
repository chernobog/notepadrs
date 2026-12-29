use egui::{ComboBox, RichText, Slider};

use crate::session::{AppSettings, AppTheme, EditorFontFamily, MAX_UI_SCALE, MIN_UI_SCALE};

/// Shows the Preferences modal (`Ctrl+,`). Returns `true` if any setting changed.
pub fn show_preferences_modal(
    open: &mut bool,
    settings: &mut AppSettings,
    available_themes: &[String],
    ctx: &egui::Context,
) -> bool {
    if !*open {
        return false;
    }

    let mut changed = false;
    let mut keep_open = *open;
    let mut close_clicked = false;

    egui::Window::new("Preferences")
        .collapsible(false)
        .resizable(false)
        .default_width(470.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .open(&mut keep_open)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;

            ui.label(RichText::new("Indentation").strong().size(13.0));
            egui::Grid::new("prefs_indent_grid")
                .num_columns(2)
                .spacing([14.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Tab width:");
                    ui.horizontal(|ui| {
                        let mut tw = settings.tab_width.clamp(1, 8);
                        if ui
                            .add(Slider::new(&mut tw, 1..=8).suffix(" cols"))
                            .changed()
                        {
                            settings.tab_width = tw;
                            changed = true;
                        }
                        for preset in [2usize, 4, 8] {
                            if ui
                                .selectable_label(settings.tab_width == preset, preset.to_string())
                                .clicked()
                            {
                                settings.tab_width = preset;
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();

                    ui.label("Indent style:");
                    if ui
                        .checkbox(
                            &mut settings.insert_spaces,
                            "Insert spaces instead of hard tabs (\\t)",
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    ui.end_row();
                });

            ui.separator();

            ui.label(RichText::new("Appearance & Scaling").strong().size(13.0));
            egui::Grid::new("prefs_appearance_grid")
                .num_columns(2)
                .spacing([14.0, 6.0])
                .show(ui, |ui| {
                    let current_theme = settings.resolved_theme();
                    ui.label("UI Theme:")
                        .on_hover_text("Controls window, menu, tab bar, sidebar, and editor canvas colors");
                    ComboBox::from_id_salt("prefs_ui_theme")
                        .selected_text(current_theme.label())
                        .width(220.0)
                        .show_ui(ui, |ui| {
                            for &theme in AppTheme::ALL {
                                if ui
                                    .selectable_label(current_theme == theme, theme.label())
                                    .clicked()
                                {
                                    settings.set_theme(theme);
                                    changed = true;
                                }
                            }
                        });
                    ui.end_row();

                    ui.label("UI Scale:")
                        .on_hover_text(
                            "Scales the entire interface (menus, tabs, sidebar, dialogs, and editor). Shortcuts: Ctrl+Shift+= / - / 0",
                        );
                    ui.vertical(|ui| {
                        let mut pct = (settings.effective_ui_scale() * 100.0).round() as u32;
                        let min_pct = (MIN_UI_SCALE * 100.0).round() as u32;
                        let max_pct = (MAX_UI_SCALE * 100.0).round() as u32;
                        if ui
                            .add(
                                Slider::new(&mut pct, min_pct..=max_pct)
                                    .step_by(5.0)
                                    .suffix("%"),
                            )
                            .changed()
                        {
                            settings.ui_scale = (pct as f32 / 100.0).clamp(MIN_UI_SCALE, MAX_UI_SCALE);
                            changed = true;
                        }
                        ui.horizontal(|ui| {
                            for preset_pct in [85u32, 100, 115, 125, 150, 175] {
                                let is_cur = pct == preset_pct;
                                if ui
                                    .selectable_label(is_cur, format!("{preset_pct}%"))
                                    .clicked()
                                {
                                    settings.ui_scale = preset_pct as f32 / 100.0;
                                    changed = true;
                                }
                            }
                        });
                    });
                    ui.end_row();

                    ui.label("Syntax Theme:")
                        .on_hover_text("Color palette for source-code syntax tokens ('Auto' matches light/dark polarity)");
                    ComboBox::from_id_salt("prefs_syntax_theme")
                        .selected_text(&settings.syntax_theme)
                        .width(220.0)
                        .show_ui(ui, |ui| {
                            for theme in available_themes {
                                if ui
                                    .selectable_label(settings.syntax_theme == *theme, theme)
                                    .clicked()
                                {
                                    settings.syntax_theme = theme.clone();
                                    changed = true;
                                }
                            }
                        });
                    ui.end_row();

                    ui.label("Font Family:");
                    ui.horizontal(|ui| {
                        for family in [EditorFontFamily::Monospace, EditorFontFamily::Proportional]
                        {
                            if ui
                                .selectable_label(settings.font_family == family, family.label())
                                .clicked()
                            {
                                settings.font_family = family;
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();

                    ui.label("Editor Font Size:")
                        .on_hover_text("Adjusts document text size independently from global UI Scale (Ctrl++ / Ctrl+- / Ctrl+0)");
                    let mut size = settings.font_size.clamp(9.0, 36.0);
                    if ui
                        .add(
                            Slider::new(&mut size, 9.0..=36.0)
                                .step_by(1.0)
                                .suffix(" pt"),
                        )
                        .changed()
                    {
                        settings.font_size = size;
                        changed = true;
                    }
                    ui.end_row();

                    ui.label("Editor Layout:");
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut settings.word_wrap, "Word Wrap").changed() {
                            changed = true;
                        }
                        if ui
                            .checkbox(&mut settings.show_line_numbers, "Line Numbers")
                            .changed()
                        {
                            changed = true;
                        }
                    });
                    ui.end_row();

                    ui.label("Symbols:");
                    if ui
                        .checkbox(&mut settings.show_whitespace, "Show Whitespace & EOL")
                        .changed()
                    {
                        changed = true;
                    }
                    ui.end_row();
                });

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Reset Defaults").clicked() {
                    let ws = settings.workspace_root.clone();
                    let recent = settings.recent_files.clone();
                    *settings = AppSettings {
                        workspace_root: ws,
                        recent_files: recent,
                        ..AppSettings::default()
                    };
                    changed = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        close_clicked = true;
                    }
                });
            });
        });

    *open = keep_open && !close_clicked;
    changed
}
