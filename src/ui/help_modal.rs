use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};

use crate::ui::theme::ThemePalette;

/// Active tab inside the in-app Help & Quick Guide modal (`F1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HelpTab {
    #[default]
    Features,
    Shortcuts,
    About,
}

#[derive(Debug, Default)]
pub struct HelpModalState {
    pub open: bool,
    pub tab: HelpTab,
}

impl HelpModalState {
    pub fn open_on(&mut self, tab: HelpTab) {
        self.tab = tab;
        self.open = true;
    }
}

/// Renders the tabbed Help & Quick Guide modal explaining NotepadRS panels, shortcuts, and security.
pub fn show_help_modal(state: &mut HelpModalState, palette: &ThemePalette, ctx: &egui::Context) {
    if !state.open {
        return;
    }

    let mut keep_open = state.open;
    let mut close_clicked = false;

    egui::Window::new("NotepadRS Help & Quick Guide")
        .collapsible(false)
        .resizable(true)
        .default_width(640.0)
        .default_height(500.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .open(&mut keep_open)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut state.tab, HelpTab::Features, "Features & Panels");
                ui.selectable_value(&mut state.tab, HelpTab::Shortcuts, "Keyboard Shortcuts");
                ui.selectable_value(&mut state.tab, HelpTab::About, "About & Security");
            });
            ui.separator();

            egui::ScrollArea::vertical()
                .id_salt("notepadrs_help_scroll")
                .max_height(390.0)
                .auto_shrink([false, false])
                .show(ui, |ui| match state.tab {
                    HelpTab::Features => render_features_tab(palette, ui),
                    HelpTab::Shortcuts => render_shortcuts_tab(palette, ui),
                    HelpTab::About => render_about_tab(palette, ui),
                });

            ui.separator();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Tip: Hover any toolbar button, panel header, or status bar item for inline cues.")
                        .size(11.5)
                        .color(ui.visuals().weak_text_color()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        close_clicked = true;
                    }
                });
            });
        });

    state.open = keep_open && !close_clicked;
}

fn render_feature_card(title: &str, badge: &str, body: &str, palette: &ThemePalette, ui: &mut Ui) {
    Frame::new()
        .fill(palette.card_bg)
        .stroke(Stroke::new(1.0, palette.card_border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).strong().size(13.0));
                if !badge.is_empty() {
                    ui.label(
                        RichText::new(badge)
                            .monospace()
                            .size(11.0)
                            .color(palette.accent),
                    );
                }
            });
            ui.add_space(3.0);
            ui.label(RichText::new(body).size(12.0));
        });
    ui.add_space(6.0);
}

fn render_features_tab(palette: &ThemePalette, ui: &mut Ui) {
    render_feature_card(
        "Notes Explorer (Sidebar)",
        "Ctrl+B",
        "Shows two sections:\n\
         • Open Notes — every open tab and unsaved scratchpad (automatically backed up between sessions).\n\
         • Workspace Folder — open any local folder to browse notes & code in a tree, filter by filename, or click '+ Note' to create a new file on disk.",
        palette,
        ui,
    );
    render_feature_card(
        "Tabs, Scratchpads & Session Restore",
        "Ctrl+N · Ctrl+Shift+T",
        "Create instant scratchpads without saving first — NotepadRS persists unsaved buffers automatically across restarts. Drag tabs to reorder, right-click for Close Others / Open in Split View / Copy Path, and press Ctrl+Shift+T to reopen closed tabs.",
        palette,
        ui,
    );
    render_feature_card(
        "Split View & Live Markdown Preview",
        "Ctrl+\\ · Ctrl+Shift+M",
        "Edit two tabs side by side in Split View, or open the live GitHub-Flavored Markdown Preview (with clickable task checkboxes that update your document directly).",
        palette,
        ui,
    );
    render_feature_card(
        "Search, Replace in Files & Diff / Compare",
        "Ctrl+F · Ctrl+Shift+F",
        "Search with literal or regex patterns across the active tab, all open tabs, or an entire folder (with live progress, cancellation, and dry-run preview). Use Search -> Compare to view side-by-side diffs against saved disk files or another tab.",
        palette,
        ui,
    );
    render_feature_card(
        "Themes & Scalable UI",
        "View -> Theme / UI Scale",
        "Switch between Light, Dark, Pure Black (OLED), and Dark Blue Abyss themes at any time. Adjust UI Scale (75%–200%) to scale menus, tabs, panels, and dialogs globally, independently from Editor Font Size (Ctrl++ / Ctrl+-).",
        palette,
        ui,
    );
    render_feature_card(
        "Bookmarks, Code Editing & Large Files",
        "Ctrl+F2 · Alt+Up/Down · Ctrl+/",
        "Click the line-number gutter or press Ctrl+F2 to bookmark lines (copy or delete all bookmarked lines from Search -> Bookmarks). Files >= 4 MB automatically open in a fast virtualized viewer with a one-click Full Editor switch.",
        palette,
        ui,
    );
    render_feature_card(
        "Sandboxed WASM Plugins & Signed Registries",
        "Ctrl+Shift+X",
        "Extend NotepadRS with WebAssembly plugins running inside a pure-Rust interpreter sandbox with zero filesystem/network access. Every plugin requires explicit capability approval and Ed25519 signature verification before running.",
        palette,
        ui,
    );
}

fn render_shortcuts_tab(palette: &ThemePalette, ui: &mut Ui) {
    let groups: &[(&str, &[(&str, &str)])] = &[
        (
            "Files & Tabs",
            &[
                ("Ctrl+N", "New scratchpad tab"),
                ("Ctrl+O", "Open file(s)"),
                ("Ctrl+S / Ctrl+Shift+S", "Save / Save As"),
                ("Ctrl+W", "Close active tab"),
                ("Ctrl+Shift+T", "Reopen last closed tab"),
                ("Ctrl+Tab / Ctrl+Shift+Tab", "Next / previous tab"),
                (
                    "Ctrl+P",
                    "Quick Switcher (fuzzy jump to tab or folder file)",
                ),
                ("Ctrl+Shift+P", "Command Palette (all commands & plugins)"),
            ],
        ),
        (
            "Editing",
            &[
                ("Ctrl+Z / Ctrl+Y", "Undo / Redo"),
                ("Tab / Shift+Tab", "Indent / unindent line or selection"),
                (
                    "Alt+Up / Alt+Down",
                    "Move current line or selected lines up/down",
                ),
                ("Ctrl+/", "Toggle language-aware line comment"),
                ("Ctrl+D", "Duplicate current line"),
            ],
        ),
        (
            "Search & Bookmarks",
            &[
                ("Ctrl+F / Ctrl+H", "Find / Replace in active tab"),
                ("F3 / Shift+F3", "Find next / previous match"),
                ("Ctrl+Shift+F", "Find in all open tabs"),
                ("Ctrl+G", "Go to line number"),
                ("Ctrl+F2", "Toggle bookmark on current line"),
                ("F2 / Shift+F2", "Jump to next / previous bookmark"),
            ],
        ),
        (
            "View, Scaling & Panels",
            &[
                ("Ctrl+B", "Toggle Notes Explorer sidebar"),
                ("Ctrl+\\", "Toggle Split View"),
                ("Ctrl+Shift+M", "Toggle Markdown Preview"),
                ("Alt+Z", "Toggle Word Wrap"),
                (
                    "Ctrl++ / Ctrl+- / Ctrl+0",
                    "Editor font zoom in / out / reset",
                ),
                (
                    "Ctrl+Shift+= / - / 0",
                    "Global UI Scale up / down / reset (100%)",
                ),
                ("Ctrl+,", "Open Preferences"),
                ("Ctrl+Shift+X", "Open Plugin Manager"),
                ("F1", "Open this Help & Quick Guide"),
                ("Esc", "Close active dialog or bottom panel"),
            ],
        ),
    ];

    for (heading, rows) in groups {
        ui.label(
            RichText::new(*heading)
                .strong()
                .size(13.0)
                .color(palette.accent),
        );
        ui.add_space(3.0);
        egui::Grid::new(("help_shortcuts", *heading))
            .num_columns(2)
            .spacing([18.0, 4.0])
            .striped(true)
            .show(ui, |ui| {
                for (keys, desc) in *rows {
                    ui.label(RichText::new(*keys).monospace().strong().size(12.0));
                    ui.label(RichText::new(*desc).size(12.0));
                    ui.end_row();
                }
            });
        ui.add_space(10.0);
    }
}

fn render_about_tab(palette: &ThemePalette, ui: &mut Ui) {
    render_feature_card(
        "NotepadRS",
        concat!("v", env!("CARGO_PKG_VERSION")),
        "A fast, cross-platform note and code editor inspired by Notepad++, written in pure Rust with egui/eframe.",
        palette,
        ui,
    );
    render_feature_card(
        "Security-First Architecture",
        "Zero unsafe in host",
        "• Plugins execute inside a pure-Rust wasmi WebAssembly interpreter (no native DLLs, no JIT/RWX, no WASI/FS/network).\n\
         • Ed25519 full-envelope signatures + SHA-256 lockfile pinning protect against tampering and silent capability escalation.\n\
         • Launch with `notepadrs --safe-mode` at any time to disable all plugins.",
        palette,
        ui,
    );
}
