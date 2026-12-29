use std::fs;
use std::path::{Path, PathBuf};

use egui::{Color32, Key, RichText, Ui};

use crate::document::Document;
use crate::search::is_ignored_dir;

const MAX_TREE_DEPTH: usize = 8;
const MAX_TREE_ENTRIES: usize = 4000;

/// Node in the workspace folder tree.
#[derive(Debug, Clone)]
pub enum FileTreeNode {
    Dir {
        name: String,
        path: PathBuf,
        children: Vec<FileTreeNode>,
    },
    File {
        name: String,
        path: PathBuf,
    },
}

/// Persistent state for the Notes & Folder Sidebar.
#[derive(Debug, Default)]
pub struct SidebarState {
    pub root_dir: Option<PathBuf>,
    pub tree: Vec<FileTreeNode>,
    pub flat_files: Vec<PathBuf>,
    pub filter: String,
    pub creating_note: bool,
    pub new_note_name: String,
    pub focus_new_note: bool,
}

impl SidebarState {
    /// Sets the workspace folder root and scans its directory tree.
    pub fn set_root(&mut self, dir: PathBuf) {
        self.root_dir = Some(dir);
        self.refresh();
    }

    /// Re-scans the current workspace folder from disk.
    pub fn refresh(&mut self) {
        self.tree.clear();
        self.flat_files.clear();
        let Some(root) = self.root_dir.clone() else {
            return;
        };
        if !root.is_dir() {
            return;
        }
        // Canonicalize once here; since `scan_dir_recursive` skips symlinks, every scanned
        // path in `tree` and `flat_files` is already canonical (zero per-frame syscalls).
        let scan_root = root.canonicalize().unwrap_or(root);
        let mut count = 0usize;
        self.tree = scan_dir_recursive(&scan_root, 1, &mut count, &mut self.flat_files);
    }
}

/// Actions emitted by the sidebar.
#[derive(Debug, Clone)]
pub enum SidebarAction {
    OpenFolderDialog,
    SelectTab(usize),
    OpenFile(PathBuf),
    CreateNoteInFolder(PathBuf),
    NewScratchpad,
    Refresh,
}

pub fn show_sidebar(
    state: &mut SidebarState,
    documents: &[Document],
    active_tab: usize,
    palette: &crate::ui::theme::ThemePalette,
    ui: &mut Ui,
) -> Option<SidebarAction> {
    let mut action = None;

    let active_file_path = documents
        .get(active_tab)
        .and_then(|d| d.canonical_path.as_deref().or(d.path.as_deref()));

    let dirty_dot = Color32::from_rgb(228, 92, 82);
    let active_highlight = palette.accent;

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0;

        // Top toolbar with inline `?` cue explaining Notes Explorer
        ui.horizontal(|ui| {
            ui.label(RichText::new("Notes Explorer").strong().size(13.0));
            ui.label(
                RichText::new("ⓘ")
                    .size(12.0)
                    .color(ui.visuals().weak_text_color()),
            )
            .on_hover_text(
                "Notes Explorer (Ctrl+B)\n\n\
                 • Open Notes: All active tabs and unsaved scratchpads (auto-backed up across sessions).\n\
                 • Workspace Folder: Browse a folder of notes or code files on disk, filter by filename, or click '+ Note' to create a new file there.",
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("↻")
                    .on_hover_text("Rescan the workspace folder on disk for new or renamed files")
                    .clicked()
                {
                    action = Some(SidebarAction::Refresh);
                }
                let new_note_tip = if state.root_dir.is_some() {
                    "Create a new note file inside the open workspace folder (defaults to .md)"
                } else {
                    "Create a new unsaved scratchpad tab (open a folder below to save notes on disk)"
                };
                if ui
                    .small_button("+ Note")
                    .on_hover_text(new_note_tip)
                    .clicked()
                {
                    if state.root_dir.is_some() {
                        state.creating_note = !state.creating_note;
                        state.new_note_name.clear();
                        state.focus_new_note = state.creating_note;
                    } else {
                        action = Some(SidebarAction::NewScratchpad);
                    }
                }
            });
        });

        // Inline new-note input when a workspace folder is open
        if state.creating_note {
            if let Some(root) = state.root_dir.clone() {
                ui.horizontal(|ui| {
                    let edit = ui
                        .add(
                            egui::TextEdit::singleline(&mut state.new_note_name)
                                .hint_text("note-name.md")
                                .desired_width(ui.available_width() - 48.0),
                        )
                        .on_hover_text(
                            "Enter a filename (extension defaults to .md) and press Enter",
                        );
                    if state.focus_new_note {
                        edit.request_focus();
                        state.focus_new_note = false;
                    }
                    let submitted = (edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                        || ui.small_button("Add").clicked();
                    if submitted {
                        let trimmed = state.new_note_name.trim();
                        if !trimmed.is_empty() {
                            let file_name = if trimmed.contains('.') {
                                trimmed.to_owned()
                            } else {
                                format!("{trimmed}.md")
                            };
                            if crate::fs_util::is_safe_single_filename(&file_name) {
                                action =
                                    Some(SidebarAction::CreateNoteInFolder(root.join(file_name)));
                                state.creating_note = false;
                                state.new_note_name.clear();
                            }
                        }
                    }
                });
            }
        }

        // Filter box
        ui.add(
            egui::TextEdit::singleline(&mut state.filter)
                .hint_text("Filter notes & files...")
                .desired_width(f32::INFINITY),
        )
        .on_hover_text("Filter both Open Notes and Workspace Folder items by filename");

        ui.separator();

        let filter_lower = state.filter.trim().to_ascii_lowercase();

        egui::ScrollArea::vertical()
            .id_salt("notepadrs_sidebar_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // 1. Open Tabs / Scratchpads section
                let open_header = egui::CollapsingHeader::new(
                    RichText::new(format!("Open Notes ({})", documents.len()))
                        .strong()
                        .size(12.0),
                )
                .id_salt("sidebar_open_notes")
                .default_open(true)
                .show(ui, |ui| {
                    for (idx, doc) in documents.iter().enumerate() {
                        if !filter_lower.is_empty()
                            && !doc.title.to_ascii_lowercase().contains(&filter_lower)
                        {
                            continue;
                        }
                        let is_active = idx == active_tab;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if doc.is_dirty {
                                ui.label(RichText::new("●").size(9.0).color(dirty_dot))
                                    .on_hover_text("Unsaved changes");
                            } else {
                                ui.add_space(10.0);
                            }
                            let label = if is_active {
                                RichText::new(&doc.title).strong().color(active_highlight)
                            } else {
                                RichText::new(&doc.title)
                            };
                            let tip = doc
                                .path
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| {
                                    "Unsaved scratchpad (auto-backed up between sessions)"
                                        .to_owned()
                                });
                            if ui
                                .selectable_label(is_active, label)
                                .on_hover_text(tip)
                                .clicked()
                            {
                                action = Some(SidebarAction::SelectTab(idx));
                            }
                        });
                    }
                });
                open_header.header_response.on_hover_text(
                    "Open tabs and auto-backed-up scratchpads. Click any item to switch to it.",
                );

                ui.add_space(6.0);

                // 2. Folder Explorer section
                let folder_header = state
                    .root_dir
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| format!("Folder: {}", n.to_string_lossy()))
                    .unwrap_or_else(|| "Workspace Folder".to_owned());

                let folder_resp = egui::CollapsingHeader::new(
                    RichText::new(folder_header).strong().size(12.0),
                )
                .id_salt("sidebar_folder_tree")
                .default_open(true)
                .show(ui, |ui| {
                    if state.root_dir.is_none() {
                        egui::Frame::new()
                            .fill(palette.card_bg)
                            .stroke(egui::Stroke::new(1.0, palette.card_border))
                            .corner_radius(egui::CornerRadius::same(4))
                            .inner_margin(egui::Margin::same(8))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("No folder open yet")
                                        .strong()
                                        .size(11.5),
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(
                                        "Pick a local notes or project folder to browse files in a tree, filter by name, and create new notes directly on disk.",
                                    )
                                    .size(11.0)
                                    .color(ui.visuals().weak_text_color()),
                                );
                                ui.add_space(6.0);
                                if ui.button("Open Folder...").clicked() {
                                    action = Some(SidebarAction::OpenFolderDialog);
                                }
                            });
                    } else {
                        if ui
                            .small_button("Change Folder...")
                            .on_hover_text("Choose a different root folder for Notes Explorer")
                            .clicked()
                        {
                            action = Some(SidebarAction::OpenFolderDialog);
                        }
                        ui.add_space(4.0);
                        if state.tree.is_empty() {
                            ui.label(
                                RichText::new("(Empty folder — click '+ Note' above to add a file)")
                                    .italics()
                                    .size(11.5)
                                    .color(ui.visuals().weak_text_color()),
                            );
                        } else {
                            render_tree_nodes(
                                &state.tree,
                                &filter_lower,
                                active_file_path,
                                active_highlight,
                                ui,
                                &mut action,
                            );
                        }
                    }
                });
                folder_resp.header_response.on_hover_text(
                    "Browse files in a folder on disk. Click a file to open it in a tab.",
                );
            });
    });

    action
}

fn render_tree_nodes(
    nodes: &[FileTreeNode],
    filter_lower: &str,
    active_path: Option<&Path>,
    active_color: Color32,
    ui: &mut Ui,
    action: &mut Option<SidebarAction>,
) {
    for node in nodes {
        match node {
            FileTreeNode::Dir {
                name,
                path,
                children,
            } => {
                if !filter_lower.is_empty() && !subtree_matches(node, filter_lower) {
                    continue;
                }
                let header =
                    egui::CollapsingHeader::new(RichText::new(format!("▸ {name}")).size(12.0))
                        .id_salt(("tree_dir", path))
                        .default_open(!filter_lower.is_empty());
                header.show(ui, |ui| {
                    render_tree_nodes(
                        children,
                        filter_lower,
                        active_path,
                        active_color,
                        ui,
                        action,
                    );
                });
            }
            FileTreeNode::File { name, path } => {
                if !filter_lower.is_empty() && !name.to_ascii_lowercase().contains(filter_lower) {
                    continue;
                }
                let is_active = active_path.is_some_and(|ap| path.as_path() == ap);
                let text = if is_active {
                    RichText::new(name).size(12.0).strong().color(active_color)
                } else {
                    RichText::new(name).size(12.0)
                };
                if ui.selectable_label(is_active, text).clicked() {
                    *action = Some(SidebarAction::OpenFile(path.clone()));
                }
            }
        }
    }
}

fn subtree_matches(node: &FileTreeNode, filter_lower: &str) -> bool {
    match node {
        FileTreeNode::File { name, .. } => name.to_ascii_lowercase().contains(filter_lower),
        FileTreeNode::Dir { name, children, .. } => {
            name.to_ascii_lowercase().contains(filter_lower)
                || children.iter().any(|c| subtree_matches(c, filter_lower))
        }
    }
}

fn scan_dir_recursive(
    dir: &Path,
    depth: usize,
    count: &mut usize,
    flat_files: &mut Vec<PathBuf>,
) -> Vec<FileTreeNode> {
    if depth > MAX_TREE_DEPTH || *count >= MAX_TREE_ENTRIES {
        return Vec::new();
    }

    let Ok(read_dir) = fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut dirs = Vec::new();
    let mut files = Vec::new();

    for entry in read_dir.flatten() {
        if *count >= MAX_TREE_ENTRIES {
            break;
        }
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if file_type.is_dir() {
            if is_ignored_dir(&path, depth) {
                continue;
            }
            dirs.push((name, path));
        } else if file_type.is_file() {
            files.push((name, path));
        }
    }

    dirs.sort_by_key(|a| a.0.to_ascii_lowercase());
    files.sort_by_key(|a| a.0.to_ascii_lowercase());

    let mut nodes = Vec::with_capacity(dirs.len() + files.len());
    for (name, path) in dirs {
        *count += 1;
        let children = scan_dir_recursive(&path, depth + 1, count, flat_files);
        nodes.push(FileTreeNode::Dir {
            name,
            path,
            children,
        });
    }
    for (name, path) in files {
        *count += 1;
        flat_files.push(path.clone());
        nodes.push(FileTreeNode::File { name, path });
    }

    nodes
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn scans_folder_tree_sorting_dirs_first_and_skipping_ignored() {
        let dir = tempdir().unwrap();
        fs::create_dir(dir.path().join("notes")).unwrap();
        fs::create_dir(dir.path().join(".git")).unwrap();
        fs::write(dir.path().join(".git/config"), "ignored").unwrap();
        fs::write(dir.path().join("notes/todo.md"), "# Todo").unwrap();
        fs::write(dir.path().join("alpha.txt"), "a").unwrap();

        let mut sidebar = SidebarState::default();
        sidebar.set_root(dir.path().to_path_buf());

        assert_eq!(sidebar.tree.len(), 2);
        assert!(matches!(&sidebar.tree[0], FileTreeNode::Dir { name, .. } if name == "notes"));
        assert!(matches!(&sidebar.tree[1], FileTreeNode::File { name, .. } if name == "alpha.txt"));
        assert_eq!(sidebar.flat_files.len(), 2);
    }
}
