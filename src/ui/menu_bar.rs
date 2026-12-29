use std::path::PathBuf;

use egui::Ui;

use crate::document::{LineEnding, TextEncoding};
use crate::session::AppTheme;
use crate::ui::help_modal::HelpTab;
use crate::ui::NotepadRsApp;

/// Actions triggered from the top menu bar so mutations happen cleanly after menu rendering.
#[derive(Debug, Clone)]
pub enum MenuAction {
    NewTab,
    OpenFiles,
    OpenFolder,
    ReopenClosedTab,
    OpenRecentFile(PathBuf),
    ClearRecentFiles,
    Save,
    SaveAs,
    SaveAll,
    ReloadFromDisk,
    CloseActiveTab,
    CloseAllTabs,
    Exit,
    Undo,
    Redo,
    MoveLinesUp,
    MoveLinesDown,
    ToggleLineComment,
    TrimTrailingWhitespace,
    DuplicateCurrentLine,
    OpenFind,
    OpenReplace,
    FindNext,
    FindPrev,
    FindInOpenTabs,
    FindInFiles,
    CompareWithSaved,
    CompareTabs,
    OpenQuickSwitcher,
    OpenCommandPalette,
    OpenGotoLine,
    OpenPreferences,
    ToggleBookmark,
    NextBookmark,
    PrevBookmark,
    CopyBookmarkedLines,
    DeleteBookmarkedLines,
    ClearBookmarks,
    ToggleSidebar,
    ToggleSplitView,
    ToggleMarkdownPreview,
    ToggleDiagnostics,
    ToggleWordWrap,
    ToggleLineNumbers,
    ToggleShowWhitespace,
    SetTheme(AppTheme),
    CycleTheme,
    UiScaleUp,
    UiScaleDown,
    UiScaleReset,
    SetUiScale(f32),
    ZoomIn,
    ZoomOut,
    ResetZoom,
    SetLineEnding(LineEnding),
    SetEncoding(TextEncoding),
    SetLanguage(String),
    OpenPluginManager,
    ReloadPlugins,
    RunPluginCommand {
        plugin_id: String,
        command_id: String,
    },
    OpenHelp(HelpTab),
}

pub fn show_menu_bar(app: &mut NotepadRsApp, ui: &mut Ui) -> Option<MenuAction> {
    let mut action = None;

    let active_line_ending = app.active_doc().line_ending;
    let active_encoding = app.active_doc().encoding;
    let active_language = app.active_doc().language.clone();
    let word_wrap = app.settings.word_wrap;
    let show_line_numbers = app.settings.show_line_numbers;
    let show_whitespace = app.settings.show_whitespace;
    let active_theme = app.settings.resolved_theme();
    let ui_scale = app.settings.effective_ui_scale();
    let show_sidebar = app.settings.show_sidebar;
    let split_view = app.settings.split_view;
    let markdown_preview = app.settings.markdown_preview;
    let has_closed_tabs = app.has_closed_tabs();
    let recent_files = app.settings.recent_files.clone();

    egui::MenuBar::new().ui(ui, |ui| {
        ui.menu_button("File", |ui| {
            if ui
                .add(egui::Button::new("New").shortcut_text("Ctrl+N"))
                .clicked()
            {
                action = Some(MenuAction::NewTab);
                ui.close();
            }
            if ui
                .add(egui::Button::new("Open...").shortcut_text("Ctrl+O"))
                .clicked()
            {
                action = Some(MenuAction::OpenFiles);
                ui.close();
            }
            if ui.button("Open Notes Folder...").clicked() {
                action = Some(MenuAction::OpenFolder);
                ui.close();
            }
            if ui
                .add_enabled(
                    has_closed_tabs,
                    egui::Button::new("Reopen Closed Tab").shortcut_text("Ctrl+Shift+T"),
                )
                .clicked()
            {
                action = Some(MenuAction::ReopenClosedTab);
                ui.close();
            }
            ui.menu_button("Recent Files", |ui| {
                if recent_files.is_empty() {
                    ui.add_enabled(false, egui::Button::new("(No recent files)"));
                } else {
                    for path in &recent_files {
                        let label = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string());
                        if ui
                            .button(label)
                            .on_hover_text(path.display().to_string())
                            .clicked()
                        {
                            action = Some(MenuAction::OpenRecentFile(path.clone()));
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("Clear Recent Files").clicked() {
                        action = Some(MenuAction::ClearRecentFiles);
                        ui.close();
                    }
                }
            });
            ui.separator();
            if ui
                .add(egui::Button::new("Save").shortcut_text("Ctrl+S"))
                .clicked()
            {
                action = Some(MenuAction::Save);
                ui.close();
            }
            if ui
                .add(egui::Button::new("Save As...").shortcut_text("Ctrl+Shift+S"))
                .clicked()
            {
                action = Some(MenuAction::SaveAs);
                ui.close();
            }
            if ui.button("Save All").clicked() {
                action = Some(MenuAction::SaveAll);
                ui.close();
            }
            if app.active_doc().path.is_some() && ui.button("Reload from Disk").clicked() {
                action = Some(MenuAction::ReloadFromDisk);
                ui.close();
            }
            ui.separator();
            if ui
                .add(egui::Button::new("Close Tab").shortcut_text("Ctrl+W"))
                .clicked()
            {
                action = Some(MenuAction::CloseActiveTab);
                ui.close();
            }
            if ui.button("Close All Tabs").clicked() {
                action = Some(MenuAction::CloseAllTabs);
                ui.close();
            }
            ui.separator();
            if ui.button("Exit").clicked() {
                action = Some(MenuAction::Exit);
                ui.close();
            }
        });

        ui.menu_button("Edit", |ui| {
            let can_undo = app.active_doc().undo.can_undo();
            let can_redo = app.active_doc().undo.can_redo();
            if ui
                .add_enabled(can_undo, egui::Button::new("Undo").shortcut_text("Ctrl+Z"))
                .clicked()
            {
                action = Some(MenuAction::Undo);
                ui.close();
            }
            if ui
                .add_enabled(can_redo, egui::Button::new("Redo").shortcut_text("Ctrl+Y"))
                .clicked()
            {
                action = Some(MenuAction::Redo);
                ui.close();
            }
            ui.separator();
            if ui
                .add(egui::Button::new("Move Line Up").shortcut_text("Alt+Up"))
                .clicked()
            {
                action = Some(MenuAction::MoveLinesUp);
                ui.close();
            }
            if ui
                .add(egui::Button::new("Move Line Down").shortcut_text("Alt+Down"))
                .clicked()
            {
                action = Some(MenuAction::MoveLinesDown);
                ui.close();
            }
            if ui
                .add(egui::Button::new("Toggle Line Comment").shortcut_text("Ctrl+/"))
                .clicked()
            {
                action = Some(MenuAction::ToggleLineComment);
                ui.close();
            }
            if ui
                .add(egui::Button::new("Duplicate Current Line").shortcut_text("Ctrl+D"))
                .clicked()
            {
                action = Some(MenuAction::DuplicateCurrentLine);
                ui.close();
            }
            if ui.button("Trim Trailing Whitespace").clicked() {
                action = Some(MenuAction::TrimTrailingWhitespace);
                ui.close();
            }
            ui.separator();
            ui.menu_button("EOL Conversion", |ui| {
                for &le in LineEnding::all() {
                    if ui
                        .selectable_label(active_line_ending == le, le.label())
                        .clicked()
                    {
                        action = Some(MenuAction::SetLineEnding(le));
                        ui.close();
                    }
                }
            });
            ui.separator();
            if ui
                .add(egui::Button::new("Preferences...").shortcut_text("Ctrl+,"))
                .clicked()
            {
                action = Some(MenuAction::OpenPreferences);
                ui.close();
            }
        });

        ui.menu_button("Search", |ui| {
            if ui
                .add(egui::Button::new("Command Palette...").shortcut_text("Ctrl+Shift+P"))
                .clicked()
            {
                action = Some(MenuAction::OpenCommandPalette);
                ui.close();
            }
            if ui
                .add(egui::Button::new("Quick Switcher...").shortcut_text("Ctrl+P"))
                .clicked()
            {
                action = Some(MenuAction::OpenQuickSwitcher);
                ui.close();
            }
            ui.separator();
            if ui
                .add(egui::Button::new("Find...").shortcut_text("Ctrl+F"))
                .clicked()
            {
                action = Some(MenuAction::OpenFind);
                ui.close();
            }
            if ui
                .add(egui::Button::new("Replace...").shortcut_text("Ctrl+H"))
                .clicked()
            {
                action = Some(MenuAction::OpenReplace);
                ui.close();
            }
            if ui
                .add(egui::Button::new("Find in All Open Tabs...").shortcut_text("Ctrl+Shift+F"))
                .clicked()
            {
                action = Some(MenuAction::FindInOpenTabs);
                ui.close();
            }
            if ui.button("Find in Files...").clicked() {
                action = Some(MenuAction::FindInFiles);
                ui.close();
            }
            ui.separator();
            if ui
                .add_enabled(
                    app.active_doc().path.is_some(),
                    egui::Button::new("Compare Active Tab with Saved"),
                )
                .clicked()
            {
                action = Some(MenuAction::CompareWithSaved);
                ui.close();
            }
            if ui.button("Compare Two Tabs...").clicked() {
                action = Some(MenuAction::CompareTabs);
                ui.close();
            }
            ui.separator();
            if ui
                .add(egui::Button::new("Find Next").shortcut_text("F3"))
                .clicked()
            {
                action = Some(MenuAction::FindNext);
                ui.close();
            }
            if ui
                .add(egui::Button::new("Find Previous").shortcut_text("Shift+F3"))
                .clicked()
            {
                action = Some(MenuAction::FindPrev);
                ui.close();
            }
            ui.separator();
            if ui
                .add(egui::Button::new("Go to Line...").shortcut_text("Ctrl+G"))
                .clicked()
            {
                action = Some(MenuAction::OpenGotoLine);
                ui.close();
            }
            ui.separator();
            let bm_count = app.active_doc().bookmarks.len();
            ui.menu_button(format!("Bookmarks ({bm_count})"), |ui| {
                if ui
                    .add(egui::Button::new("Toggle Bookmark").shortcut_text("Ctrl+F2"))
                    .clicked()
                {
                    action = Some(MenuAction::ToggleBookmark);
                    ui.close();
                }
                if ui
                    .add_enabled(
                        bm_count > 0,
                        egui::Button::new("Next Bookmark").shortcut_text("F2"),
                    )
                    .clicked()
                {
                    action = Some(MenuAction::NextBookmark);
                    ui.close();
                }
                if ui
                    .add_enabled(
                        bm_count > 0,
                        egui::Button::new("Previous Bookmark").shortcut_text("Shift+F2"),
                    )
                    .clicked()
                {
                    action = Some(MenuAction::PrevBookmark);
                    ui.close();
                }
                ui.separator();
                if ui
                    .add_enabled(bm_count > 0, egui::Button::new("Copy Bookmarked Lines"))
                    .clicked()
                {
                    action = Some(MenuAction::CopyBookmarkedLines);
                    ui.close();
                }
                if ui
                    .add_enabled(bm_count > 0, egui::Button::new("Delete Bookmarked Lines"))
                    .clicked()
                {
                    action = Some(MenuAction::DeleteBookmarkedLines);
                    ui.close();
                }
                if ui
                    .add_enabled(bm_count > 0, egui::Button::new("Clear All Bookmarks"))
                    .clicked()
                {
                    action = Some(MenuAction::ClearBookmarks);
                    ui.close();
                }
            });
        });

        ui.menu_button("View", |ui| {
            let mut sb = show_sidebar;
            if ui
                .checkbox(&mut sb, "Notes Explorer (Ctrl+B)")
                .on_hover_text(
                    "Show/hide the left sidebar with Open Notes (scratchpads) and Workspace Folder browser",
                )
                .changed()
            {
                action = Some(MenuAction::ToggleSidebar);
                ui.close();
            }
            let mut split = split_view;
            if ui
                .checkbox(&mut split, "Split View (Ctrl+\\)")
                .on_hover_text("View and edit two documents side by side")
                .changed()
            {
                action = Some(MenuAction::ToggleSplitView);
                ui.close();
            }
            let mut preview = markdown_preview;
            if ui
                .checkbox(&mut preview, "Markdown Preview (Ctrl+Shift+M)")
                .on_hover_text("Live rendered GitHub-Flavored Markdown preview beside the editor")
                .changed()
            {
                action = Some(MenuAction::ToggleMarkdownPreview);
                ui.close();
            }
            let mut diag = app.diagnostics.open;
            if ui
                .checkbox(&mut diag, "Diagnostics Panel")
                .on_hover_text("Show warnings, errors, and info diagnostics emitted by plugins")
                .changed()
            {
                action = Some(MenuAction::ToggleDiagnostics);
                ui.close();
            }
            ui.separator();
            let mut wrap = word_wrap;
            if ui.checkbox(&mut wrap, "Word Wrap (Alt+Z)").changed() {
                action = Some(MenuAction::ToggleWordWrap);
                ui.close();
            }
            let mut line_nums = show_line_numbers;
            if ui.checkbox(&mut line_nums, "Show Line Numbers").changed() {
                action = Some(MenuAction::ToggleLineNumbers);
                ui.close();
            }
            let mut ws = show_whitespace;
            if ui.checkbox(&mut ws, "Show Whitespace & EOL").changed() {
                action = Some(MenuAction::ToggleShowWhitespace);
                ui.close();
            }
            ui.separator();

            ui.menu_button(format!("Theme ({})", active_theme.short_label()), |ui| {
                for &theme in AppTheme::ALL {
                    if ui
                        .selectable_label(active_theme == theme, theme.label())
                        .clicked()
                    {
                        action = Some(MenuAction::SetTheme(theme));
                        ui.close();
                    }
                }
            });

            let ui_scale_pct = (ui_scale * 100.0).round() as u32;
            ui.menu_button(format!("UI Scale ({ui_scale_pct}%)"), |ui| {
                if ui
                    .add(egui::Button::new("Scale Up (+10%)").shortcut_text("Ctrl+Shift+="))
                    .clicked()
                {
                    action = Some(MenuAction::UiScaleUp);
                    ui.close();
                }
                if ui
                    .add(egui::Button::new("Scale Down (-10%)").shortcut_text("Ctrl+Shift+-"))
                    .clicked()
                {
                    action = Some(MenuAction::UiScaleDown);
                    ui.close();
                }
                if ui
                    .add(egui::Button::new("Reset UI Scale (100%)").shortcut_text("Ctrl+Shift+0"))
                    .clicked()
                {
                    action = Some(MenuAction::UiScaleReset);
                    ui.close();
                }
                ui.separator();
                for &preset in &[0.85f32, 1.0, 1.15, 1.25, 1.5, 1.75, 2.0] {
                    let pct = (preset * 100.0).round() as u32;
                    if ui
                        .selectable_label(ui_scale_pct == pct, format!("{pct}%"))
                        .clicked()
                    {
                        action = Some(MenuAction::SetUiScale(preset));
                        ui.close();
                    }
                }
            });

            ui.separator();
            if ui
                .add(egui::Button::new("Editor Zoom In").shortcut_text("Ctrl++"))
                .on_hover_text("Increase editor document font size only")
                .clicked()
            {
                action = Some(MenuAction::ZoomIn);
                ui.close();
            }
            if ui
                .add(egui::Button::new("Editor Zoom Out").shortcut_text("Ctrl+-"))
                .on_hover_text("Decrease editor document font size only")
                .clicked()
            {
                action = Some(MenuAction::ZoomOut);
                ui.close();
            }
            if ui
                .add(egui::Button::new("Restore Editor Zoom").shortcut_text("Ctrl+0"))
                .clicked()
            {
                action = Some(MenuAction::ResetZoom);
                ui.close();
            }
        });

        ui.menu_button("Encoding", |ui| {
            for &enc in TextEncoding::all() {
                if ui
                    .selectable_label(active_encoding == enc, enc.label())
                    .clicked()
                {
                    action = Some(MenuAction::SetEncoding(enc));
                    ui.close();
                }
            }
        });

        ui.menu_button("Language", |ui| {
            egui::ScrollArea::vertical()
                .max_height(360.0)
                .show(ui, |ui| {
                    for lang in app.highlighter.languages() {
                        if ui
                            .selectable_label(active_language == *lang, lang)
                            .clicked()
                        {
                            action = Some(MenuAction::SetLanguage(lang.clone()));
                            ui.close();
                        }
                    }
                });
        });

        let plugins_label = if app.plugin_manager.safe_mode {
            "Plugins (Safe Mode)"
        } else {
            "Plugins"
        };
        ui.menu_button(plugins_label, |ui| {
            if ui
                .add(egui::Button::new("Plugin Manager...").shortcut_text("Ctrl+Shift+X"))
                .on_hover_text(
                    "Install, review capabilities, approve, or run sandboxed WebAssembly plugins",
                )
                .clicked()
            {
                action = Some(MenuAction::OpenPluginManager);
                ui.close();
            }
            if ui.button("Reload & Verify Plugins").clicked() {
                action = Some(MenuAction::ReloadPlugins);
                ui.close();
            }

            if !app.plugin_manager.safe_mode {
                let trusted: Vec<_> = app
                    .plugin_manager
                    .plugins
                    .iter()
                    .filter(|p| p.trust.can_execute())
                    .collect();
                if !trusted.is_empty() {
                    ui.separator();
                    for plugin in trusted {
                        ui.menu_button(&plugin.manifest.name, |ui| {
                            for cmd in &plugin.manifest.commands {
                                if ui.button(&cmd.title).clicked() {
                                    action = Some(MenuAction::RunPluginCommand {
                                        plugin_id: plugin.manifest.id.clone(),
                                        command_id: cmd.id.clone(),
                                    });
                                    ui.close();
                                }
                            }
                        });
                    }
                }
            }
        });

        ui.menu_button("Help", |ui| {
            if ui
                .add(egui::Button::new("Quick Guide & Feature Tour").shortcut_text("F1"))
                .on_hover_text("Explains Notes Explorer, Split View, Themes, UI Scale, and Plugins")
                .clicked()
            {
                action = Some(MenuAction::OpenHelp(HelpTab::Features));
                ui.close();
            }
            if ui.button("Keyboard Shortcuts").clicked() {
                action = Some(MenuAction::OpenHelp(HelpTab::Shortcuts));
                ui.close();
            }
            ui.separator();
            if ui.button("About NotepadRS & Security").clicked() {
                action = Some(MenuAction::OpenHelp(HelpTab::About));
                ui.close();
            }
        });
    });

    action
}
