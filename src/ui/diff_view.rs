use egui::{Align, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke, Vec2};

use crate::diff::{compute_diff, DiffLineKind, DiffReport};
use crate::document::Document;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffRightSource {
    Tab(usize),
    DiskSaved,
}

#[derive(Debug, Default)]
pub struct DiffViewState {
    pub open: bool,
    pub left_tab_idx: usize,
    pub right_source: Option<DiffRightSource>,
    pub only_changes: bool,
    pub active_hunk: usize,
    scroll_to_row: Option<usize>,
    cached_key: Option<CacheKey>,
    cached_report: Option<DiffReport>,
    last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CacheKey {
    left_id: u64,
    left_rev: u64,
    right_source: DiffRightSource,
    right_id: u64,
    right_rev: u64,
    disk_len: u64,
}

impl DiffViewState {
    pub fn open_compare_with_saved(&mut self, tab_idx: usize) {
        self.open = true;
        self.left_tab_idx = tab_idx;
        self.right_source = Some(DiffRightSource::DiskSaved);
        self.active_hunk = 0;
        self.scroll_to_row = None;
        self.invalidate();
    }

    pub fn open_compare_tabs(&mut self, left_idx: usize, right_idx: usize) {
        self.open = true;
        self.left_tab_idx = left_idx;
        self.right_source = Some(DiffRightSource::Tab(right_idx));
        self.active_hunk = 0;
        self.scroll_to_row = None;
        self.invalidate();
    }

    pub fn invalidate(&mut self) {
        self.cached_key = None;
        self.cached_report = None;
        self.last_error = None;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.scroll_to_row = None;
    }
}

fn format_diff_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\t' => out.push_str("    "),
            '\r' | '\0' => {}
            // Strip BiDi override characters to prevent visual spoofing in diff panes.
            '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => {}
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn ensure_report(state: &mut DiffViewState, documents: &[Document]) {
    if documents.is_empty() {
        state.cached_report = None;
        state.last_error = Some("No open tabs to compare.".to_owned());
        return;
    }

    if state.left_tab_idx >= documents.len() {
        state.left_tab_idx = 0;
    }

    let right_source = match state.right_source {
        Some(DiffRightSource::Tab(idx)) if idx < documents.len() => DiffRightSource::Tab(idx),
        Some(DiffRightSource::Tab(_)) => {
            let fallback = if documents.len() > 1 {
                usize::from(state.left_tab_idx == 0)
            } else {
                0
            };
            DiffRightSource::Tab(fallback)
        }
        Some(DiffRightSource::DiskSaved) => DiffRightSource::DiskSaved,
        None => {
            if documents.len() > 1 {
                DiffRightSource::Tab(usize::from(state.left_tab_idx == 0))
            } else {
                DiffRightSource::DiskSaved
            }
        }
    };
    state.right_source = Some(right_source);

    let left_doc = &documents[state.left_tab_idx];

    match right_source {
        DiffRightSource::DiskSaved => {
            let disk_len = left_doc
                .path
                .as_deref()
                .and_then(|p| std::fs::metadata(p).ok())
                .map(|m| m.len())
                .unwrap_or(0);
            let key = CacheKey {
                left_id: left_doc.id,
                left_rev: left_doc.revision,
                right_source,
                right_id: left_doc.id,
                right_rev: left_doc.revision,
                disk_len,
            };
            if state.cached_key.as_ref() == Some(&key)
                && (state.cached_report.is_some() || state.last_error.is_some())
            {
                return;
            }
            state.cached_key = Some(key);
            state.last_error = None;

            let Some(path) = left_doc.path.clone() else {
                state.cached_report = None;
                state.last_error = Some(format!(
                    "'{}' has not been saved to disk yet. Switch to Compare Two Tabs to compare scratchpads.",
                    left_doc.title
                ));
                return;
            };

            match Document::open_from_path(0, path, left_doc.language.clone()) {
                Ok(saved_doc) => {
                    let report = compute_diff(
                        format!("{} (Saved on Disk)", left_doc.title),
                        &saved_doc.content,
                        format!("{} (Current Buffer)", left_doc.title),
                        &left_doc.content,
                    );
                    state.active_hunk = 0;
                    state.cached_report = Some(report);
                }
                Err(err) => {
                    state.cached_report = None;
                    state.last_error = Some(format!("Could not read saved file from disk: {err}"));
                }
            }
        }
        DiffRightSource::Tab(right_idx) => {
            let right_doc = &documents[right_idx];
            let key = CacheKey {
                left_id: left_doc.id,
                left_rev: left_doc.revision,
                right_source,
                right_id: right_doc.id,
                right_rev: right_doc.revision,
                disk_len: 0,
            };
            if state.cached_key.as_ref() == Some(&key) && state.cached_report.is_some() {
                return;
            }
            state.cached_key = Some(key);
            state.last_error = None;
            let report = compute_diff(
                left_doc.title.clone(),
                &left_doc.content,
                right_doc.title.clone(),
                &right_doc.content,
            );
            state.active_hunk = 0;
            state.cached_report = Some(report);
        }
    }
}

/// Renders the Notepad++-style side-by-side Diff / Compare View inside the central area.
pub fn show_diff_view(
    ui: &mut egui::Ui,
    state: &mut DiffViewState,
    documents: &[Document],
    dark_mode: bool,
    font_size: f32,
    font_family: egui::FontFamily,
) {
    ensure_report(state, documents);

    let (
        header_bg,
        border_col,
        gutter_bg,
        gutter_text,
        code_text,
        added_bg,
        removed_bg,
        changed_bg,
        empty_bg,
        hunk_accent,
    ) = if dark_mode {
        (
            Color32::from_rgb(33, 37, 45),
            Color32::from_rgb(56, 62, 74),
            Color32::from_rgb(26, 29, 36),
            Color32::from_rgb(130, 140, 158),
            Color32::from_rgb(225, 229, 236),
            Color32::from_rgb(24, 62, 36),
            Color32::from_rgb(74, 28, 32),
            Color32::from_rgb(76, 56, 22),
            Color32::from_rgb(22, 24, 30),
            Color32::from_rgb(96, 165, 250),
        )
    } else {
        (
            Color32::from_rgb(238, 241, 246),
            Color32::from_rgb(206, 212, 222),
            Color32::from_rgb(245, 247, 250),
            Color32::from_rgb(115, 122, 134),
            Color32::from_rgb(30, 34, 42),
            Color32::from_rgb(218, 246, 224),
            Color32::from_rgb(252, 224, 224),
            Color32::from_rgb(254, 242, 204),
            Color32::from_rgb(242, 244, 247),
            Color32::from_rgb(37, 99, 235),
        )
    };

    // --- Toolbar ---
    egui::Frame::NONE
        .fill(header_bg)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .stroke(Stroke::new(1.0, border_col))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Compare");
                ui.separator();

                let is_saved_mode = matches!(state.right_source, Some(DiffRightSource::DiskSaved));

                if ui.selectable_label(is_saved_mode, "With Saved").clicked() {
                    state.right_source = Some(DiffRightSource::DiskSaved);
                    state.invalidate();
                }
                if ui.selectable_label(!is_saved_mode, "Two Tabs").clicked() {
                    let right_idx = if documents.len() > 1 {
                        usize::from(state.left_tab_idx == 0)
                    } else {
                        0
                    };
                    state.right_source = Some(DiffRightSource::Tab(right_idx));
                    state.invalidate();
                }

                ui.separator();

                if !documents.is_empty() {
                    let left_label = documents
                        .get(state.left_tab_idx)
                        .map(|d| d.title.as_str())
                        .unwrap_or("Tab");
                    egui::ComboBox::from_id_salt("diff_left_tab")
                        .selected_text(if is_saved_mode {
                            format!("Tab: {left_label}")
                        } else {
                            format!("Left: {left_label}")
                        })
                        .show_ui(ui, |ui| {
                            for (idx, doc) in documents.iter().enumerate() {
                                if ui
                                    .selectable_value(&mut state.left_tab_idx, idx, &doc.title)
                                    .changed()
                                {
                                    state.invalidate();
                                }
                            }
                        });

                    if let Some(DiffRightSource::Tab(mut right_idx)) = state.right_source {
                        if ui
                            .button("⇄")
                            .on_hover_text("Swap left and right")
                            .clicked()
                        {
                            std::mem::swap(&mut state.left_tab_idx, &mut right_idx);
                            state.right_source = Some(DiffRightSource::Tab(right_idx));
                            state.invalidate();
                        }

                        let right_label = documents
                            .get(right_idx)
                            .map(|d| d.title.as_str())
                            .unwrap_or("Tab");
                        egui::ComboBox::from_id_salt("diff_right_tab")
                            .selected_text(format!("Right: {right_label}"))
                            .show_ui(ui, |ui| {
                                for (idx, doc) in documents.iter().enumerate() {
                                    if ui
                                        .selectable_value(&mut right_idx, idx, &doc.title)
                                        .changed()
                                    {
                                        state.right_source = Some(DiffRightSource::Tab(right_idx));
                                        state.invalidate();
                                    }
                                }
                            });
                    }
                }

                ui.separator();

                if ui
                    .checkbox(&mut state.only_changes, "Only Changes")
                    .changed()
                {
                    state.scroll_to_row = Some(0);
                }

                let hunk_count = state
                    .cached_report
                    .as_ref()
                    .map(|r| r.hunk_starts.len())
                    .unwrap_or(0);

                let nav_enabled = hunk_count > 0;
                if ui
                    .add_enabled(nav_enabled, egui::Button::new("◀ Prev Diff"))
                    .clicked()
                {
                    if state.active_hunk == 0 {
                        state.active_hunk = hunk_count.saturating_sub(1);
                    } else {
                        state.active_hunk -= 1;
                    }
                    state.scroll_to_row = target_display_row(state);
                }
                if ui
                    .add_enabled(nav_enabled, egui::Button::new("Next Diff ▶"))
                    .clicked()
                {
                    state.active_hunk = (state.active_hunk + 1) % hunk_count.max(1);
                    state.scroll_to_row = target_display_row(state);
                }

                if ui.button("↻ Refresh").clicked() {
                    state.invalidate();
                }

                if let Some(report) = &state.cached_report {
                    ui.separator();
                    if report.is_identical() {
                        ui.label(
                            RichText::new("Identical")
                                .color(Color32::from_rgb(74, 222, 128))
                                .strong(),
                        );
                    } else {
                        ui.label(
                            RichText::new(format!("+{}", report.added))
                                .color(if dark_mode {
                                    Color32::from_rgb(134, 239, 172)
                                } else {
                                    Color32::from_rgb(22, 128, 60)
                                })
                                .strong(),
                        );
                        ui.label(
                            RichText::new(format!("-{}", report.removed))
                                .color(if dark_mode {
                                    Color32::from_rgb(252, 165, 165)
                                } else {
                                    Color32::from_rgb(185, 28, 28)
                                })
                                .strong(),
                        );
                        ui.label(
                            RichText::new(format!("~{}", report.changed))
                                .color(if dark_mode {
                                    Color32::from_rgb(253, 224, 71)
                                } else {
                                    Color32::from_rgb(161, 98, 7)
                                })
                                .strong(),
                        );
                        if hunk_count > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "(Diff {}/{})",
                                    (state.active_hunk + 1).min(hunk_count),
                                    hunk_count
                                ))
                                .weak(),
                            );
                        }
                    }
                    if report.truncated {
                        ui.label(
                            RichText::new("⚠ Truncated (large diff)")
                                .color(Color32::from_rgb(245, 158, 11)),
                        );
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("✕ Close").clicked() {
                        state.close();
                    }
                });
            });
        });

    if let Some(err) = &state.last_error {
        ui.add_space(16.0);
        ui.centered_and_justified(|ui| {
            ui.label(RichText::new(err).color(Color32::from_rgb(245, 158, 11)));
        });
        return;
    }

    let Some(report) = state.cached_report.as_ref() else {
        return;
    };

    // Build displayed row index mapping (either all rows or only non-equal rows).
    let display_indices: Vec<usize> = if state.only_changes {
        report
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| (r.kind != DiffLineKind::Equal).then_some(i))
            .collect()
    } else {
        (0..report.rows.len()).collect()
    };

    // Column headers
    let total_width = ui.available_width().max(200.0);
    let half_width = (total_width - 2.0) * 0.5;
    let gutter_width = 48.0;

    egui::Frame::NONE
        .fill(gutter_bg)
        .stroke(Stroke::new(0.5, border_col))
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new((half_width - 8.0).max(80.0), 18.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.label(RichText::new(&report.left_label).strong().small());
                    },
                );
                ui.separator();
                ui.allocate_ui_with_layout(
                    Vec2::new((half_width - 8.0).max(80.0), 18.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.label(RichText::new(&report.right_label).strong().small());
                    },
                );
            });
        });

    if display_indices.is_empty() {
        ui.add_space(16.0);
        ui.centered_and_justified(|ui| {
            ui.label("No differences to display.");
        });
        return;
    }

    let font_id = FontId::new(font_size, font_family);
    let row_height = (font_size * 1.45).max(18.0);
    let active_hunk_row = report.hunk_starts.get(state.active_hunk).copied();

    let mut scroll_area = egui::ScrollArea::vertical()
        .id_salt("diff_view_scroll")
        .auto_shrink([false, false]);

    if let Some(target_row) = state.scroll_to_row.take() {
        let offset = (target_row.saturating_sub(2) as f32 * row_height).max(0.0);
        scroll_area = scroll_area.vertical_scroll_offset(offset);
    }

    scroll_area.show_rows(
        ui,
        row_height,
        display_indices.len(),
        |ui, visible_range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let row_width = ui.available_width().max(200.0);
            let pane_w = (row_width - 2.0) * 0.5;

            for disp_idx in visible_range {
                let row_idx = display_indices[disp_idx];
                let row = &report.rows[row_idx];
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(row_width, row_height), Sense::hover());

                let left_rect = Rect::from_min_size(rect.min, Vec2::new(pane_w, row_height));
                let divider_x = rect.min.x + pane_w + 1.0;
                let right_rect = Rect::from_min_size(
                    egui::pos2(divider_x + 1.0, rect.min.y),
                    Vec2::new(pane_w, row_height),
                );

                let (left_bg, right_bg) = match row.kind {
                    DiffLineKind::Equal => (Color32::TRANSPARENT, Color32::TRANSPARENT),
                    DiffLineKind::Added => (empty_bg, added_bg),
                    DiffLineKind::Removed => (removed_bg, empty_bg),
                    DiffLineKind::Changed => (changed_bg, changed_bg),
                };

                let painter = ui.painter();
                if left_bg != Color32::TRANSPARENT {
                    painter.rect_filled(left_rect, CornerRadius::ZERO, left_bg);
                }
                if right_bg != Color32::TRANSPARENT {
                    painter.rect_filled(right_rect, CornerRadius::ZERO, right_bg);
                }

                // Gutter fills
                let left_gutter =
                    Rect::from_min_size(left_rect.min, Vec2::new(gutter_width, row_height));
                let right_gutter =
                    Rect::from_min_size(right_rect.min, Vec2::new(gutter_width, row_height));
                painter.rect_filled(left_gutter, CornerRadius::ZERO, gutter_bg);
                painter.rect_filled(right_gutter, CornerRadius::ZERO, gutter_bg);

                // Active hunk accent bar
                if active_hunk_row == Some(row_idx) {
                    let stripe = Rect::from_min_size(left_rect.min, Vec2::new(3.0, row_height));
                    painter.rect_filled(stripe, CornerRadius::ZERO, hunk_accent);
                }

                // Line numbers
                if let Some(ln) = row.left_line_no {
                    painter.text(
                        egui::pos2(left_gutter.max.x - 6.0, left_gutter.center().y),
                        egui::Align2::RIGHT_CENTER,
                        ln.to_string(),
                        font_id.clone(),
                        gutter_text,
                    );
                }
                if let Some(ln) = row.right_line_no {
                    painter.text(
                        egui::pos2(right_gutter.max.x - 6.0, right_gutter.center().y),
                        egui::Align2::RIGHT_CENTER,
                        ln.to_string(),
                        font_id.clone(),
                        gutter_text,
                    );
                }

                // Clipped code text on left & right halves
                let left_code_rect = Rect::from_min_max(
                    egui::pos2(left_gutter.max.x + 6.0, left_rect.min.y),
                    egui::pos2(left_rect.max.x - 4.0, left_rect.max.y),
                );
                let right_code_rect = Rect::from_min_max(
                    egui::pos2(right_gutter.max.x + 6.0, right_rect.min.y),
                    egui::pos2(right_rect.max.x - 4.0, right_rect.max.y),
                );

                if !row.left_text.is_empty() {
                    let text = format_diff_line(&row.left_text);
                    painter.with_clip_rect(left_code_rect).text(
                        egui::pos2(left_code_rect.min.x, left_code_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        text,
                        font_id.clone(),
                        code_text,
                    );
                }
                if !row.right_text.is_empty() {
                    let text = format_diff_line(&row.right_text);
                    painter.with_clip_rect(right_code_rect).text(
                        egui::pos2(right_code_rect.min.x, right_code_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        text,
                        font_id.clone(),
                        code_text,
                    );
                }

                // Center divider
                painter.line_segment(
                    [
                        egui::pos2(divider_x, rect.min.y),
                        egui::pos2(divider_x, rect.max.y),
                    ],
                    Stroke::new(1.0, border_col),
                );
            }
        },
    );
}

fn target_display_row(state: &DiffViewState) -> Option<usize> {
    let report = state.cached_report.as_ref()?;
    let raw_row = *report.hunk_starts.get(state.active_hunk)?;
    if !state.only_changes {
        return Some(raw_row);
    }
    let mut disp_idx = 0usize;
    for (idx, row) in report.rows.iter().enumerate() {
        if idx == raw_row {
            return Some(disp_idx);
        }
        if row.kind != DiffLineKind::Equal {
            disp_idx += 1;
        }
    }
    None
}
