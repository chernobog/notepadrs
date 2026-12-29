use egui::{Color32, Key, RichText};

use crate::plugins::manager::PluginManager;
use crate::ui::menu_bar::MenuAction;
use crate::ui::quick_switcher::fuzzy_score;

/// State for the unified `Ctrl+Shift+P` Command Palette.
#[derive(Debug, Default)]
pub struct CommandPaletteState {
    pub open: bool,
    pub query: String,
    pub selected_idx: usize,
    pub request_focus: bool,
}

#[derive(Debug, Clone)]
struct PaletteEntry {
    title: String,
    category: String,
    shortcut: &'static str,
    score: i32,
    action: MenuAction,
}

pub fn show_command_palette(
    state: &mut CommandPaletteState,
    plugin_manager: &PluginManager,
    dark_mode: bool,
    ctx: &egui::Context,
) -> Option<MenuAction> {
    if !state.open {
        return None;
    }

    let mut entries = build_entries(&state.query, plugin_manager);
    entries.truncate(50);

    if state.selected_idx >= entries.len() {
        state.selected_idx = entries.len().saturating_sub(1);
    }

    let mut triggered = None;
    let mut close = false;

    ctx.input_mut(|i| {
        if i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) && !entries.is_empty() {
            state.selected_idx = (state.selected_idx + 1) % entries.len();
        }
        if i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) && !entries.is_empty() {
            state.selected_idx = (state.selected_idx + entries.len() - 1) % entries.len();
        }
        if i.consume_key(egui::Modifiers::NONE, Key::Enter) {
            if let Some(entry) = entries.get(state.selected_idx) {
                triggered = Some(entry.action.clone());
                close = true;
            }
        }
        if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
            close = true;
        }
    });

    let cat_color = if dark_mode {
        Color32::from_rgb(120, 185, 140)
    } else {
        Color32::from_rgb(35, 125, 72)
    };

    let mut open = true;
    egui::Window::new("Command Palette")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .default_width(560.0)
        .max_width(560.0)
        .anchor(egui::Align2::CENTER_TOP, [0.0, 68.0])
        .open(&mut open)
        .show(ctx, |ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut state.query)
                    .hint_text("Type a command or plugin action... (Up/Down, Enter)")
                    .desired_width(f32::INFINITY),
            );
            if state.request_focus {
                edit.request_focus();
                state.request_focus = false;
            }
            if edit.changed() {
                state.selected_idx = 0;
            }

            ui.separator();

            if entries.is_empty() {
                ui.label(
                    RichText::new("No matching commands.")
                        .italics()
                        .color(ui.visuals().weak_text_color()),
                );
            } else {
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for (idx, entry) in entries.iter().enumerate() {
                            let selected = idx == state.selected_idx;
                            let clicked = ui
                                .horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("[{}]", entry.category))
                                            .size(10.5)
                                            .monospace()
                                            .color(cat_color),
                                    );
                                    let text = if selected {
                                        RichText::new(&entry.title).strong()
                                    } else {
                                        RichText::new(&entry.title)
                                    };
                                    let btn = ui.selectable_label(selected, text);
                                    if !entry.shortcut.is_empty() {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(entry.shortcut)
                                                        .size(11.0)
                                                        .monospace()
                                                        .color(ui.visuals().weak_text_color()),
                                                );
                                            },
                                        );
                                    }
                                    btn.clicked()
                                })
                                .inner;
                            if clicked {
                                triggered = Some(entry.action.clone());
                                close = true;
                            }
                        }
                    });
            }
        });

    if !open || close {
        state.open = false;
    }

    triggered
}

fn build_entries(query: &str, plugin_manager: &PluginManager) -> Vec<PaletteEntry> {
    let builtins: Vec<(&str, &str, &str, MenuAction)> = vec![
        ("File", "New Scratchpad Tab", "Ctrl+N", MenuAction::NewTab),
        ("File", "Open File...", "Ctrl+O", MenuAction::OpenFiles),
        ("File", "Open Notes Folder...", "", MenuAction::OpenFolder),
        (
            "File",
            "Reopen Closed Tab",
            "Ctrl+Shift+T",
            MenuAction::ReopenClosedTab,
        ),
        ("File", "Save", "Ctrl+S", MenuAction::Save),
        ("File", "Save As...", "Ctrl+Shift+S", MenuAction::SaveAs),
        ("File", "Save All", "", MenuAction::SaveAll),
        ("File", "Reload from Disk", "", MenuAction::ReloadFromDisk),
        ("File", "Close Tab", "Ctrl+W", MenuAction::CloseActiveTab),
        ("Edit", "Undo", "Ctrl+Z", MenuAction::Undo),
        ("Edit", "Redo", "Ctrl+Y", MenuAction::Redo),
        ("Edit", "Move Line Up", "Alt+Up", MenuAction::MoveLinesUp),
        (
            "Edit",
            "Move Line Down",
            "Alt+Down",
            MenuAction::MoveLinesDown,
        ),
        (
            "Edit",
            "Toggle Line Comment",
            "Ctrl+/",
            MenuAction::ToggleLineComment,
        ),
        (
            "Edit",
            "Duplicate Current Line",
            "Ctrl+D",
            MenuAction::DuplicateCurrentLine,
        ),
        (
            "Edit",
            "Trim Trailing Whitespace",
            "",
            MenuAction::TrimTrailingWhitespace,
        ),
        (
            "Edit",
            "Open Preferences...",
            "Ctrl+,",
            MenuAction::OpenPreferences,
        ),
        ("Search", "Find...", "Ctrl+F", MenuAction::OpenFind),
        ("Search", "Replace...", "Ctrl+H", MenuAction::OpenReplace),
        (
            "Search",
            "Find in All Open Tabs...",
            "Ctrl+Shift+F",
            MenuAction::FindInOpenTabs,
        ),
        ("Search", "Find in Files...", "", MenuAction::FindInFiles),
        (
            "Search",
            "Compare Active Tab with Saved",
            "",
            MenuAction::CompareWithSaved,
        ),
        ("Search", "Compare Two Tabs...", "", MenuAction::CompareTabs),
        (
            "Search",
            "Quick Switcher...",
            "Ctrl+P",
            MenuAction::OpenQuickSwitcher,
        ),
        (
            "Search",
            "Go to Line...",
            "Ctrl+G",
            MenuAction::OpenGotoLine,
        ),
        (
            "Search",
            "Bookmark: Toggle Bookmark",
            "Ctrl+F2",
            MenuAction::ToggleBookmark,
        ),
        (
            "Search",
            "Bookmark: Next Bookmark",
            "F2",
            MenuAction::NextBookmark,
        ),
        (
            "Search",
            "Bookmark: Previous Bookmark",
            "Shift+F2",
            MenuAction::PrevBookmark,
        ),
        (
            "Search",
            "Bookmark: Copy Bookmarked Lines",
            "",
            MenuAction::CopyBookmarkedLines,
        ),
        (
            "Search",
            "Bookmark: Delete Bookmarked Lines",
            "",
            MenuAction::DeleteBookmarkedLines,
        ),
        (
            "Search",
            "Bookmark: Clear All Bookmarks",
            "",
            MenuAction::ClearBookmarks,
        ),
        (
            "View",
            "Toggle Show Whitespace & EOL",
            "",
            MenuAction::ToggleShowWhitespace,
        ),
        (
            "View",
            "Toggle Notes Sidebar",
            "Ctrl+B",
            MenuAction::ToggleSidebar,
        ),
        (
            "View",
            "Toggle Split View",
            "Ctrl+\\",
            MenuAction::ToggleSplitView,
        ),
        (
            "View",
            "Toggle Live Markdown Preview",
            "Ctrl+Shift+M",
            MenuAction::ToggleMarkdownPreview,
        ),
        (
            "View",
            "Toggle Diagnostics Panel",
            "",
            MenuAction::ToggleDiagnostics,
        ),
        (
            "View",
            "Toggle Word Wrap",
            "Alt+Z",
            MenuAction::ToggleWordWrap,
        ),
        (
            "View",
            "Toggle Line Numbers",
            "",
            MenuAction::ToggleLineNumbers,
        ),
        (
            "View",
            "Theme: Light",
            "",
            MenuAction::SetTheme(crate::session::AppTheme::Light),
        ),
        (
            "View",
            "Theme: Dark",
            "",
            MenuAction::SetTheme(crate::session::AppTheme::Dark),
        ),
        (
            "View",
            "Theme: Pure Black (OLED)",
            "",
            MenuAction::SetTheme(crate::session::AppTheme::PureBlack),
        ),
        (
            "View",
            "Theme: Dark Blue Abyss",
            "",
            MenuAction::SetTheme(crate::session::AppTheme::AbyssBlue),
        ),
        ("View", "Cycle Theme", "", MenuAction::CycleTheme),
        (
            "View",
            "UI Scale: Increase (+10%)",
            "Ctrl+Shift+=",
            MenuAction::UiScaleUp,
        ),
        (
            "View",
            "UI Scale: Decrease (-10%)",
            "Ctrl+Shift+-",
            MenuAction::UiScaleDown,
        ),
        (
            "View",
            "UI Scale: Reset (100%)",
            "Ctrl+Shift+0",
            MenuAction::UiScaleReset,
        ),
        ("View", "Editor Zoom In", "Ctrl++", MenuAction::ZoomIn),
        ("View", "Editor Zoom Out", "Ctrl+-", MenuAction::ZoomOut),
        ("View", "Reset Editor Zoom", "Ctrl+0", MenuAction::ResetZoom),
        (
            "Help",
            "Quick Guide & Feature Tour",
            "F1",
            MenuAction::OpenHelp(crate::ui::help_modal::HelpTab::Features),
        ),
        (
            "Help",
            "Keyboard Shortcuts",
            "",
            MenuAction::OpenHelp(crate::ui::help_modal::HelpTab::Shortcuts),
        ),
        (
            "Plugins",
            "Open Plugin Manager...",
            "Ctrl+Shift+X",
            MenuAction::OpenPluginManager,
        ),
        (
            "Plugins",
            "Reload & Verify Plugins",
            "",
            MenuAction::ReloadPlugins,
        ),
    ];

    let mut out = Vec::new();

    for (cat, title, shortcut, action) in builtins {
        let haystack = format!("{cat}: {title}");
        if let Some(score) = fuzzy_score(query, &haystack) {
            out.push(PaletteEntry {
                title: title.to_owned(),
                category: cat.to_owned(),
                shortcut,
                score,
                action,
            });
        }
    }

    if !plugin_manager.safe_mode {
        for plugin in &plugin_manager.plugins {
            if !plugin.trust.can_execute() {
                continue;
            }
            for cmd in &plugin.manifest.commands {
                let haystack = format!("Plugin {} {}", plugin.manifest.name, cmd.title);
                if let Some(score) = fuzzy_score(query, &haystack) {
                    out.push(PaletteEntry {
                        title: format!("{}: {}", plugin.manifest.name, cmd.title),
                        category: "Plugin".to_owned(),
                        shortcut: "",
                        score: score + 4,
                        action: MenuAction::RunPluginCommand {
                            plugin_id: plugin.manifest.id.clone(),
                            command_id: cmd.id.clone(),
                        },
                    });
                }
            }
        }
    }

    out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
    out
}
