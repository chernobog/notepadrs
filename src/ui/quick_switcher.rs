use std::collections::HashSet;
use std::path::{Path, PathBuf};

use egui::{Color32, Key, RichText};

use crate::document::Document;

/// State for the Ctrl+P Quick Switcher palette.
#[derive(Debug, Default)]
pub struct QuickSwitcherState {
    pub open: bool,
    pub query: String,
    pub selected_idx: usize,
    pub request_focus: bool,
}

#[derive(Debug, Clone)]
pub enum QuickSwitchAction {
    SelectTab(usize),
    OpenFile(PathBuf),
}

#[derive(Debug, Clone)]
struct Candidate {
    label: String,
    detail: String,
    badge: &'static str,
    score: i32,
    action: QuickSwitchAction,
}

/// Fuzzy subsequence matcher returning `Some(score)` when every query char appears in order.
/// Higher scores indicate better matches (prefix, word boundaries, consecutive runs, shorter text).
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Some(0);
    }

    let c_lower: Vec<char> = candidate.to_ascii_lowercase().chars().collect();
    let q_chars: Vec<char> = q.chars().collect();

    let mut qi = 0usize;
    let mut score = 0i32;
    let mut prev_match_idx: Option<usize> = None;

    for (ci, &ch) in c_lower.iter().enumerate() {
        if qi < q_chars.len() && ch == q_chars[qi] {
            score += 10;

            if ci == 0 {
                score += 18;
            } else if matches!(c_lower[ci - 1], '/' | '\\' | '_' | '-' | '.' | ' ') {
                score += 14;
            }

            if let Some(prev) = prev_match_idx {
                if ci == prev + 1 {
                    score += 12;
                } else {
                    score -= ((ci - prev) as i32).min(8);
                }
            }

            prev_match_idx = Some(ci);
            qi += 1;
        }
    }

    if qi == q_chars.len() {
        // Prefer exact substring and shorter filenames on ties.
        if candidate.to_ascii_lowercase().contains(&q) {
            score += 20;
        }
        score -= (c_lower.len() as i32) / 4;
        Some(score)
    } else {
        None
    }
}

pub fn show_quick_switcher(
    state: &mut QuickSwitcherState,
    documents: &[Document],
    workspace_root: Option<&Path>,
    workspace_files: &[PathBuf],
    dark_mode: bool,
    ctx: &egui::Context,
) -> Option<QuickSwitchAction> {
    if !state.open {
        return None;
    }

    let mut candidates =
        collect_candidates(&state.query, documents, workspace_root, workspace_files);
    candidates.truncate(40);

    if state.selected_idx >= candidates.len() {
        state.selected_idx = candidates.len().saturating_sub(1);
    }

    // Handle keyboard navigation before rendering the modal.
    let mut triggered_action = None;
    let mut close_modal = false;

    ctx.input_mut(|i| {
        if i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) && !candidates.is_empty() {
            state.selected_idx = (state.selected_idx + 1) % candidates.len();
        }
        if i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) && !candidates.is_empty() {
            state.selected_idx = (state.selected_idx + candidates.len() - 1) % candidates.len();
        }
        if i.consume_key(egui::Modifiers::NONE, Key::Enter) {
            if let Some(cand) = candidates.get(state.selected_idx) {
                triggered_action = Some(cand.action.clone());
                close_modal = true;
            }
        }
        if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
            close_modal = true;
        }
    });

    let badge_color = if dark_mode {
        Color32::from_rgb(130, 175, 235)
    } else {
        Color32::from_rgb(40, 100, 185)
    };

    let mut open = true;
    egui::Window::new("Quick Switcher")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .default_width(520.0)
        .max_width(520.0)
        .anchor(egui::Align2::CENTER_TOP, [0.0, 72.0])
        .open(&mut open)
        .show(ctx, |ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut state.query)
                    .hint_text("Jump to open tab or workspace file... (Up/Down, Enter)")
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

            if candidates.is_empty() {
                ui.label(
                    RichText::new("No matching tabs or files.")
                        .italics()
                        .color(ui.visuals().weak_text_color()),
                );
            } else {
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .show(ui, |ui| {
                        for (idx, cand) in candidates.iter().enumerate() {
                            let selected = idx == state.selected_idx;
                            let resp = ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(cand.badge)
                                        .size(10.5)
                                        .monospace()
                                        .color(badge_color),
                                );
                                let text = if selected {
                                    RichText::new(&cand.label).strong()
                                } else {
                                    RichText::new(&cand.label)
                                };
                                let btn = ui.selectable_label(selected, text);
                                if !cand.detail.is_empty() {
                                    ui.label(
                                        RichText::new(&cand.detail)
                                            .size(11.0)
                                            .color(ui.visuals().weak_text_color()),
                                    );
                                }
                                btn
                            });
                            if resp.inner.clicked() {
                                triggered_action = Some(cand.action.clone());
                                close_modal = true;
                            }
                        }
                    });
            }
        });

    if !open || close_modal {
        state.open = false;
    }

    triggered_action
}

fn collect_candidates(
    query: &str,
    documents: &[Document],
    workspace_root: Option<&Path>,
    workspace_files: &[PathBuf],
) -> Vec<Candidate> {
    let mut results = Vec::new();
    let mut open_paths: HashSet<PathBuf> = HashSet::new();

    // 1. Open tabs (slight priority boost so active notes rank first)
    for (idx, doc) in documents.iter().enumerate() {
        let detail = doc
            .path
            .as_ref()
            .map(|p| {
                let canon = doc.canonical_path.as_ref().unwrap_or(p);
                open_paths.insert(canon.clone());
                relative_display(p, workspace_root)
            })
            .unwrap_or_else(|| "unsaved scratchpad".to_owned());

        let search_text = format!("{} {}", doc.title, detail);
        if let Some(score) = fuzzy_score(query, &search_text) {
            results.push(Candidate {
                label: doc.title.clone(),
                detail,
                badge: "[TAB]",
                score: score + 8,
                action: QuickSwitchAction::SelectTab(idx),
            });
        }
    }

    // 2. Workspace files not already open (paths in `workspace_files` are already canonicalized by SidebarState::refresh)
    for path in workspace_files {
        if open_paths.contains(path) {
            continue;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let rel = relative_display(path, workspace_root);

        if let Some(score) = fuzzy_score(query, &rel) {
            results.push(Candidate {
                label: name,
                detail: rel,
                badge: "[FILE]",
                score,
                action: QuickSwitchAction::OpenFile(path.clone()),
            });
        }
    }

    results.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
    results
}

fn relative_display(path: &Path, root: Option<&Path>) -> String {
    if let Some(r) = root {
        if let Ok(rel) = path.strip_prefix(r) {
            return rel.display().to_string();
        }
    }
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_matcher_scores_boundaries_and_rejects_non_matches() {
        let exact = fuzzy_score("mod", "src/ui/mod.rs").unwrap();
        let scattered = fuzzy_score("mod", "my_other_doc.txt").unwrap();
        assert!(exact > scattered);
        assert!(fuzzy_score("xyz", "notepadrs.rs").is_none());
        assert_eq!(fuzzy_score("", "anything.md"), Some(0));
    }
}
