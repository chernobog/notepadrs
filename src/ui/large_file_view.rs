use egui::text::LayoutJob;
use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, RichText, Sense,
    Stroke, TextFormat, Ui, Vec2,
};

use crate::document::Document;
use crate::search::SearchMatch;
use crate::ui::editor::EditorRenderResult;

/// Files at or above this byte size open in the instant O(log N) read-only Virtualized Viewer
/// by default so multi-megabyte logs never stall egui's TextEdit galley layout.
pub const LARGE_FILE_VIEWPORT_BYTES: usize = 4 * 1024 * 1024;

/// Returns true when `doc` should be rendered with the virtualized large-file viewer.
pub fn should_use_large_file_view(doc: &Document) -> bool {
    !doc.force_full_editor && doc.content.len() >= LARGE_FILE_VIEWPORT_BYTES
}

#[allow(clippy::too_many_arguments)]
pub fn show_large_file_view(
    pane_id: &'static str,
    doc: &mut Document,
    dark_mode: bool,
    font_family: FontFamily,
    show_line_numbers: bool,
    font_size: f32,
    search_matches: &[SearchMatch],
    active_match: Option<usize>,
    pending_cursor_select: &mut Option<(usize, usize)>,
    ui: &mut Ui,
) -> EditorRenderResult {
    let mut interacted = false;
    let mut bookmark_toggled = false;

    let line_count = doc.line_count().max(1);
    let row_height = (font_size * 1.45).max(17.0);

    let mut target_scroll_line_0: Option<usize> = None;
    if let Some((start_char, end_char)) = pending_cursor_select.take() {
        let clamped_end = end_char.min(doc.char_count());
        let clamped_start = start_char.min(doc.char_count());
        doc.cursor_char_index = clamped_end;
        doc.selection_char_range = if clamped_start != clamped_end {
            Some((
                clamped_start.min(clamped_end),
                clamped_start.max(clamped_end),
            ))
        } else {
            None
        };
        let (line_1based, _) = doc.char_to_line_col(clamped_end);
        target_scroll_line_0 = Some(line_1based.saturating_sub(1));
    }

    let (
        banner_bg,
        banner_border,
        gutter_bg,
        gutter_border,
        gutter_text,
        gutter_active_bg,
        gutter_active_text,
        code_text,
        active_row_bg,
        match_bg,
        active_match_bg,
    ) = if dark_mode {
        (
            Color32::from_rgb(38, 44, 58),
            Color32::from_rgb(66, 76, 98),
            Color32::from_rgb(28, 31, 38),
            Color32::from_rgb(48, 53, 64),
            Color32::from_rgb(112, 120, 138),
            Color32::from_rgb(42, 47, 58),
            Color32::from_rgb(225, 230, 240),
            Color32::from_rgb(220, 224, 232),
            Color32::from_rgba_unmultiplied(70, 92, 128, 38),
            Color32::from_rgba_unmultiplied(245, 195, 65, 95),
            Color32::from_rgba_unmultiplied(255, 145, 45, 165),
        )
    } else {
        (
            Color32::from_rgb(232, 240, 252),
            Color32::from_rgb(184, 202, 232),
            Color32::from_rgb(242, 244, 248),
            Color32::from_rgb(214, 218, 226),
            Color32::from_rgb(130, 138, 152),
            Color32::from_rgb(226, 232, 242),
            Color32::from_rgb(35, 42, 54),
            Color32::from_rgb(30, 34, 42),
            Color32::from_rgba_unmultiplied(59, 130, 246, 24),
            Color32::from_rgb(255, 234, 138),
            Color32::from_rgb(255, 184, 77),
        )
    };
    let bookmark_color = Color32::from_rgb(76, 154, 240);

    // Top info strip with one-click Full Editor override
    let size_mb = doc.content.len() as f64 / (1024.0 * 1024.0);
    egui::Frame::NONE
        .fill(banner_bg)
        .stroke(Stroke::new(0.5, banner_border))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "⚡ Large-File Fast Mode ({size_mb:.1} MB, {line_count} lines — Read-Only Virtualized)"
                    ))
                    .size(12.0)
                    .strong(),
                );
                ui.label(
                    RichText::new("Find, Go to Line, Bookmarks, and Copy Line stay instant.")
                        .size(11.5)
                        .weak(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button("Switch to Full Editor")
                        .on_hover_text(
                            "Enable full editing for this tab (may be slower on multi-MB files)",
                        )
                        .clicked()
                    {
                        doc.force_full_editor = true;
                        interacted = true;
                    }
                });
            });
        });

    let digits = line_count.to_string().len().max(4);
    let gutter_width = if show_line_numbers {
        (digits as f32) * (font_size * 0.62) + 26.0
    } else {
        0.0
    };

    let (active_line_1based, _) = doc.char_to_line_col(doc.cursor_char_index);
    let font_id = FontId::new(font_size, font_family);
    let gutter_font = FontId::monospace((font_size * 0.92).max(10.0));

    let mut scroll_area = egui::ScrollArea::both()
        .id_salt(("notepadrs_large_file_scroll", pane_id, doc.id))
        .auto_shrink([false, false]);

    if let Some(line_0) = target_scroll_line_0 {
        let offset = (line_0.saturating_sub(4) as f32 * row_height).max(0.0);
        scroll_area = scroll_area.vertical_scroll_offset(offset);
    }

    let mut toggle_bookmark_line: Option<usize> = None;
    let mut select_line_1based: Option<usize> = None;
    let mut copy_line_text: Option<String> = None;

    scroll_area.show_rows(ui, row_height, line_count, |ui, visible_range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let row_width = ui.available_width().max(1200.0);

        for line_0 in visible_range {
            let line_1 = line_0 + 1;
            let (rect, response) =
                ui.allocate_exact_size(Vec2::new(row_width, row_height), Sense::click());

            let is_active = line_1 == active_line_1based;
            let is_bookmarked = doc.bookmarks.contains(&line_1);
            let painter = ui.painter();

            if is_active {
                painter.rect_filled(rect, CornerRadius::ZERO, active_row_bg);
            }

            if show_line_numbers {
                let gutter_rect =
                    Rect::from_min_size(rect.min, Vec2::new(gutter_width, row_height));
                painter.rect_filled(
                    gutter_rect,
                    CornerRadius::ZERO,
                    if is_active {
                        gutter_active_bg
                    } else {
                        gutter_bg
                    },
                );
                painter.line_segment(
                    [
                        Pos2::new(gutter_rect.right() - 0.5, gutter_rect.top()),
                        Pos2::new(gutter_rect.right() - 0.5, gutter_rect.bottom()),
                    ],
                    Stroke::new(1.0, gutter_border),
                );
                if is_bookmarked {
                    let center = Pos2::new(gutter_rect.left() + 8.0, gutter_rect.center().y);
                    let radius = (font_size * 0.28).clamp(3.2, 5.2);
                    painter.circle_filled(center, radius, bookmark_color);
                }
                painter.text(
                    Pos2::new(gutter_rect.right() - 7.0, gutter_rect.center().y),
                    Align2::RIGHT_CENTER,
                    line_1.to_string(),
                    gutter_font.clone(),
                    if is_active {
                        gutter_active_text
                    } else {
                        gutter_text
                    },
                );
            }

            let raw_line = doc.rope_line(line_0).unwrap_or_default();

            // Binary-search `search_matches` for any hits on this 1-based line.
            let first_match = search_matches.partition_point(|m| m.line < line_1);
            let has_line_matches = search_matches
                .get(first_match)
                .is_some_and(|m| m.line == line_1);

            let code_origin = Pos2::new(rect.min.x + gutter_width + 8.0, rect.min.y);
            if has_line_matches {
                let line_start_char = doc.line_to_char(line_1);
                let line_start_byte = doc.char_to_byte(line_start_char);
                let job = build_highlighted_line_job(
                    &raw_line,
                    line_start_byte,
                    search_matches,
                    first_match,
                    line_1,
                    active_match,
                    &font_id,
                    code_text,
                    match_bg,
                    active_match_bg,
                );
                let galley = ui.painter().layout_job(job);
                let text_y = rect.center().y - galley.size().y * 0.5;
                painter.galley(Pos2::new(code_origin.x, text_y), galley, code_text);
            } else if !raw_line.is_empty() {
                let display_line = sanitize_visual_line(&raw_line, 4_096);
                painter.text(
                    Pos2::new(code_origin.x, rect.center().y),
                    Align2::LEFT_CENTER,
                    &display_line,
                    font_id.clone(),
                    code_text,
                );
            }

            if response.clicked() {
                if let Some(pos) = response.interact_pointer_pos() {
                    if show_line_numbers && pos.x < rect.min.x + gutter_width {
                        toggle_bookmark_line = Some(line_1);
                    } else {
                        select_line_1based = Some(line_1);
                    }
                } else {
                    select_line_1based = Some(line_1);
                }
            }

            response.context_menu(|ui| {
                if ui.button("Copy Line").clicked() {
                    copy_line_text = Some(raw_line.clone());
                    ui.close();
                }
                if ui.button("Toggle Bookmark").clicked() {
                    toggle_bookmark_line = Some(line_1);
                    ui.close();
                }
            });
        }
    });

    if let Some(line) = toggle_bookmark_line {
        doc.toggle_bookmark(line);
        bookmark_toggled = true;
        interacted = true;
    }
    if let Some(line) = select_line_1based {
        doc.cursor_char_index = doc.line_to_char(line);
        doc.selection_char_range = None;
        interacted = true;
    }
    if let Some(line_text) = copy_line_text {
        ui.ctx().copy_text(line_text);
        interacted = true;
    }

    EditorRenderResult {
        text_changed: false,
        interacted,
        bookmark_toggled,
    }
}

fn sanitize_visual_line(line: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(line.len().min(max_chars));
    let mut count = 0usize;
    for ch in line.chars() {
        if count >= max_chars {
            out.push('…');
            break;
        }
        match ch {
            '\t' => {
                out.push_str("    ");
                count += 4;
            }
            '\r' | '\0' => {}
            '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => {}
            c if c.is_control() => {
                out.push(' ');
                count += 1;
            }
            c => {
                out.push(c);
                count += 1;
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn build_highlighted_line_job(
    raw_line: &str,
    line_start_byte: usize,
    search_matches: &[SearchMatch],
    first_match_idx: usize,
    line_1based: usize,
    active_match: Option<usize>,
    font_id: &FontId,
    text_color: Color32,
    match_bg: Color32,
    active_match_bg: Color32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let base_fmt = TextFormat {
        font_id: font_id.clone(),
        color: text_color,
        ..Default::default()
    };

    // Cap raw line slice at 4,096 bytes on a valid char boundary so minified lines stay fast.
    let mut len = raw_line.len().min(4_096);
    while len > 0 && !raw_line.is_char_boundary(len) {
        len -= 1;
    }
    let truncated_line = &raw_line[..len];
    let mut cursor = 0usize;
    let mut idx = first_match_idx;

    while let Some(m) = search_matches.get(idx) {
        if m.line != line_1based {
            break;
        }
        let mut rel_start = m.byte_start.saturating_sub(line_start_byte).min(len);
        let mut rel_end = m.byte_end.saturating_sub(line_start_byte).min(len);
        while rel_start > 0 && !truncated_line.is_char_boundary(rel_start) {
            rel_start -= 1;
        }
        while rel_end < len && !truncated_line.is_char_boundary(rel_end) {
            rel_end += 1;
        }

        if rel_start > cursor {
            let chunk = sanitize_visual_line(&truncated_line[cursor..rel_start], 4_096);
            job.append(&chunk, 0.0, base_fmt.clone());
        }
        if rel_end > rel_start && rel_start >= cursor {
            let mut hi_fmt = base_fmt.clone();
            hi_fmt.background = if active_match == Some(idx) {
                active_match_bg
            } else {
                match_bg
            };
            let chunk = sanitize_visual_line(&truncated_line[rel_start..rel_end], 4_096);
            job.append(&chunk, 0.0, hi_fmt);
            cursor = rel_end;
        }
        idx += 1;
    }

    if cursor < len {
        let chunk = sanitize_visual_line(&truncated_line[cursor..], 4_096);
        job.append(&chunk, 0.0, base_fmt.clone());
    }
    if len < raw_line.len() {
        job.append("…", 0.0, base_fmt);
    }

    job
}
