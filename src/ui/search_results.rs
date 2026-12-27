use std::path::PathBuf;
use std::sync::atomic::Ordering;

use egui::text::LayoutJob;
use egui::{Color32, FontId, Key, RichText, TextFormat, Ui};

use crate::search::{
    BulkReplaceReport, FileSearchHit, MultiSearchReport, SearchOptions, SearchProgress,
    SearchTarget,
};

/// Scope for the bottom Search Results panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MultiSearchScope {
    OpenTabs,
    Directory,
}

/// Persistent UI state for the Notepad++-style Search Results dock panel.
#[derive(Debug)]
pub struct SearchResultsState {
    pub open: bool,
    pub scope: MultiSearchScope,
    pub options: SearchOptions,
    pub directory_input: String,
    pub file_filter: String,
    pub report: Option<MultiSearchReport>,
    pub replace_preview: Option<BulkReplaceReport>,
    pub request_focus_query: bool,
}

impl Default for SearchResultsState {
    fn default() -> Self {
        Self {
            open: false,
            scope: MultiSearchScope::OpenTabs,
            options: SearchOptions::default(),
            directory_input: String::new(),
            file_filter: String::new(),
            report: None,
            replace_preview: None,
            request_focus_query: false,
        }
    }
}

/// Actions emitted by the Search Results panel.
#[derive(Debug, Clone)]
pub enum SearchResultsAction {
    RunSearch,
    PickDirectory,
    OpenHit(FileSearchHit),
    ReplaceInOpenTabs,
    PreviewReplaceInFiles,
    ConfirmReplaceInFiles,
    CancelTask,
    Close,
}

pub fn show_search_results_panel(
    state: &mut SearchResultsState,
    workspace_root: Option<&PathBuf>,
    active_progress: Option<(&str, &SearchProgress)>,
    dark_mode: bool,
    ui: &mut Ui,
) -> Option<SearchResultsAction> {
    let mut action = None;
    let is_busy = active_progress.is_some();

    // Seed directory input with workspace folder if currently empty.
    if state.directory_input.is_empty() {
        if let Some(root) = workspace_root {
            state.directory_input = root.display().to_string();
        }
    }

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;

        // Header bar: scope selector, query, flags, Run, Close
        ui.horizontal(|ui| {
            ui.label(RichText::new("Search Results").strong().size(12.5));
            ui.separator();

            if ui
                .selectable_label(state.scope == MultiSearchScope::OpenTabs, "Open Tabs")
                .clicked()
            {
                state.scope = MultiSearchScope::OpenTabs;
                state.replace_preview = None;
            }
            if ui
                .selectable_label(state.scope == MultiSearchScope::Directory, "In Files")
                .clicked()
            {
                state.scope = MultiSearchScope::Directory;
                state.replace_preview = None;
            }

            ui.separator();

            let query_edit = ui.add(
                egui::TextEdit::singleline(&mut state.options.query)
                    .hint_text("Search across files...")
                    .desired_width(200.0),
            );
            if query_edit.changed() {
                state.replace_preview = None;
            }
            if state.request_focus_query {
                query_edit.request_focus();
                state.request_focus_query = false;
            }
            if !is_busy && query_edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                action = Some(SearchResultsAction::RunSearch);
                query_edit.request_focus();
            }

            if ui
                .selectable_label(state.options.case_sensitive, "Aa")
                .on_hover_text("Match Case")
                .clicked()
            {
                state.options.case_sensitive = !state.options.case_sensitive;
                state.replace_preview = None;
            }
            if ui
                .selectable_label(state.options.whole_word, "\\b")
                .on_hover_text("Whole Word")
                .clicked()
            {
                state.options.whole_word = !state.options.whole_word;
                state.replace_preview = None;
            }
            if ui
                .selectable_label(state.options.use_regex, ".*")
                .on_hover_text("Regular Expression")
                .clicked()
            {
                state.options.use_regex = !state.options.use_regex;
                state.replace_preview = None;
            }

            if ui
                .add_enabled(!is_busy, egui::Button::new("Find All"))
                .clicked()
            {
                action = Some(SearchResultsAction::RunSearch);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button("×")
                    .on_hover_text("Close Search Results")
                    .clicked()
                {
                    action = Some(SearchResultsAction::Close);
                }
            });
        });

        // Replace row (supports Replace in Open Tabs & two-step Preview -> Confirm Replace in Files)
        ui.horizontal(|ui| {
            ui.label(RichText::new("Replace:").size(12.0));
            let rep_edit = ui.add(
                egui::TextEdit::singleline(&mut state.options.replace_with)
                    .hint_text("Replacement text (supports $1 in regex mode)")
                    .desired_width(220.0),
            );
            if rep_edit.changed() {
                state.replace_preview = None;
            }

            let has_query = !state.options.query.is_empty();
            match state.scope {
                MultiSearchScope::OpenTabs => {
                    if ui
                        .add_enabled(
                            has_query && !is_busy,
                            egui::Button::new("Replace in Open Tabs"),
                        )
                        .on_hover_text("Replaces across all open tabs (each tab can be undone)")
                        .clicked()
                    {
                        action = Some(SearchResultsAction::ReplaceInOpenTabs);
                    }
                }
                MultiSearchScope::Directory => {
                    if ui
                        .add_enabled(
                            has_query && !is_busy,
                            egui::Button::new("Preview Replace in Files"),
                        )
                        .on_hover_text(
                            "Dry-run scan showing exact files & occurrences before modifying disk",
                        )
                        .clicked()
                    {
                        action = Some(SearchResultsAction::PreviewReplaceInFiles);
                    }
                    if let Some(ref preview) = state.replace_preview {
                        if preview.error.is_none() && preview.total_replacements > 0 {
                            let label = format!(
                                "Confirm Replace ({} hit(s) in {} file(s))",
                                preview.total_replacements, preview.files_modified
                            );
                            if ui
                                .add_enabled(
                                    !is_busy,
                                    egui::Button::new(
                                        RichText::new(label)
                                            .strong()
                                            .color(Color32::from_rgb(235, 165, 55)),
                                    ),
                                )
                                .clicked()
                            {
                                action = Some(SearchResultsAction::ConfirmReplaceInFiles);
                            }
                            if ui.small_button("Cancel").clicked() {
                                state.replace_preview = None;
                            }
                        } else if let Some(ref err) = preview.error {
                            ui.label(
                                RichText::new(format!("Replace error: {err}"))
                                    .size(11.5)
                                    .color(Color32::from_rgb(235, 95, 90)),
                            );
                        } else if preview.cancelled {
                            ui.label(
                                RichText::new("Dry-run cancelled.")
                                    .size(11.5)
                                    .color(Color32::from_rgb(235, 165, 55)),
                            );
                        } else {
                            ui.label(
                                RichText::new("Dry-run: 0 occurrences to replace.")
                                    .size(11.5)
                                    .color(ui.visuals().weak_text_color()),
                            );
                        }
                    }
                }
            }
        });

        // Directory + file filter row when in "In Files" mode
        if state.scope == MultiSearchScope::Directory {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Folder:").size(12.0));
                let dir_edit = ui.add(
                    egui::TextEdit::singleline(&mut state.directory_input)
                        .hint_text("/path/to/folder")
                        .desired_width(280.0),
                );
                if dir_edit.changed() {
                    state.replace_preview = None;
                }
                if !is_busy && dir_edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    action = Some(SearchResultsAction::RunSearch);
                }
                if ui
                    .add_enabled(!is_busy, egui::Button::new("Browse..."))
                    .clicked()
                {
                    state.replace_preview = None;
                    action = Some(SearchResultsAction::PickDirectory);
                }

                ui.add_space(6.0);
                ui.label(RichText::new("Filter:").size(12.0));
                let filter_edit = ui.add(
                    egui::TextEdit::singleline(&mut state.file_filter)
                        .hint_text("*.rs, *.md (optional)")
                        .desired_width(150.0),
                );
                if filter_edit.changed() {
                    state.replace_preview = None;
                }
                if !is_busy && filter_edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    action = Some(SearchResultsAction::RunSearch);
                }
            });
        }

        // Live progress banner while a background disk search or replace is running
        if let Some((label, progress)) = active_progress {
            let scanned = progress.files_scanned.load(Ordering::Relaxed);
            let matched = progress.files_matched.load(Ordering::Relaxed);
            let hits = progress.hits_or_replacements.load(Ordering::Relaxed);
            let cancelling = progress.is_cancelled();
            ui.horizontal(|ui| {
                ui.spinner();
                let status_text = if cancelling {
                    format!("Cancelling {label}... ({scanned} files scanned)")
                } else {
                    format!(
                        "{label}... {scanned} file(s) scanned, {matched} matched ({hits} hit(s))"
                    )
                };
                ui.label(
                    RichText::new(status_text)
                        .size(12.0)
                        .color(ui.visuals().hyperlink_color),
                );
                if ui
                    .add_enabled(!cancelling, egui::Button::new("Cancel"))
                    .clicked()
                {
                    action = Some(SearchResultsAction::CancelTask);
                }
            });
        }

        ui.separator();

        // Results body
        if let Some(report) = &state.report {
            if let Some(err) = &report.error {
                ui.label(
                    RichText::new(format!("Search error: {err}"))
                        .color(Color32::from_rgb(230, 95, 90)),
                );
                return;
            }

            let suffix = match (report.truncated, report.cancelled) {
                (true, true) => ", truncated, cancelled",
                (true, false) => ", truncated",
                (false, true) => ", cancelled",
                (false, false) => "",
            };
            let plus = if report.truncated { "+" } else { "" };
            let summary = format!(
                "Search \"{}\": {}{plus} hit(s) in {} file(s) ({} searched{suffix})",
                report.query,
                report.hits.len(),
                report.files_matched,
                report.files_searched
            );
            ui.label(
                RichText::new(summary)
                    .size(12.0)
                    .color(ui.visuals().weak_text_color()),
            );

            if report.hits.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new("No matches found.").italics());
                return;
            }

            // Group hits sequentially by target (hits from each file are already contiguous).
            let mut groups: Vec<(&SearchTarget, Vec<&FileSearchHit>)> = Vec::new();
            for hit in &report.hits {
                if let Some(last) = groups.last_mut() {
                    if *last.0 == hit.target {
                        last.1.push(hit);
                        continue;
                    }
                }
                groups.push((&hit.target, vec![hit]));
            }

            let highlight_bg = if dark_mode {
                Color32::from_rgba_unmultiplied(245, 190, 50, 110)
            } else {
                Color32::from_rgb(255, 232, 130)
            };
            let line_num_color = if dark_mode {
                Color32::from_rgb(130, 175, 235)
            } else {
                Color32::from_rgb(40, 100, 185)
            };
            let text_color = ui.visuals().text_color();

            egui::ScrollArea::vertical()
                .id_salt("notepadrs_search_results_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (group_idx, (target, hits)) in groups.into_iter().enumerate() {
                        let header = format!("{}  ({} hits)", target.display_label(), hits.len());
                        egui::CollapsingHeader::new(RichText::new(header).strong().size(12.0))
                            .id_salt(("search_group", group_idx, target.display_label()))
                            .default_open(true)
                            .show(ui, |ui| {
                                for hit in hits {
                                    let job = build_hit_layout_job(
                                        hit,
                                        line_num_color,
                                        text_color,
                                        highlight_bg,
                                    );
                                    let resp = ui.add(
                                        egui::Button::new(job)
                                            .frame(false)
                                            .wrap_mode(egui::TextWrapMode::Truncate),
                                    );
                                    if resp.clicked() {
                                        action = Some(SearchResultsAction::OpenHit(hit.clone()));
                                    }
                                }
                            });
                    }
                });
        } else {
            ui.label(
                RichText::new("Enter a search query and press Enter or click Find All.")
                    .size(12.0)
                    .color(ui.visuals().weak_text_color()),
            );
        }
    });

    action
}

fn build_hit_layout_job(
    hit: &FileSearchHit,
    line_num_color: Color32,
    text_color: Color32,
    highlight_bg: Color32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mono = FontId::monospace(12.0);

    job.append(
        &format!("  Line {:>4}: ", hit.line),
        0.0,
        TextFormat::simple(mono.clone(), line_num_color),
    );

    let snippet = &hit.line_preview;
    let (m_start, m_end) = hit.preview_match_range;
    let safe_start = clamp_to_char_boundary(snippet, m_start);
    let safe_end = clamp_to_char_boundary(snippet, m_end).max(safe_start);

    if safe_start > 0 {
        job.append(
            &snippet[..safe_start],
            0.0,
            TextFormat::simple(mono.clone(), text_color),
        );
    }
    if safe_end > safe_start {
        let mut fmt = TextFormat::simple(mono.clone(), text_color);
        fmt.background = highlight_bg;
        job.append(&snippet[safe_start..safe_end], 0.0, fmt);
    }
    if safe_end < snippet.len() {
        job.append(
            &snippet[safe_end..],
            0.0,
            TextFormat::simple(mono, text_color),
        );
    }

    job
}

fn clamp_to_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}
