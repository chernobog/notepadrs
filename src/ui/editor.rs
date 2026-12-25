use egui::text::{CCursor, CCursorRange};
use egui::{Align2, Color32, FontId, Key, Modifiers, Pos2, Rect, Stroke, TextBuffer, Ui, Vec2};

use crate::document::{
    auto_indent_newline, char_index_to_line_col, find_matching_bracket, indent_text, unindent_text,
    Document,
};
use crate::search::SearchMatch;
use crate::syntax::SyntaxHighlighter;

const TAB_WIDTH: usize = 4;

pub struct EditorRenderResult {
    pub text_changed: bool,
    pub interacted: bool,
}

/// Deterministic `egui::Id` for an editor pane's `TextEdit` widget.
pub fn editor_widget_id(pane_id: &'static str, doc_id: u64) -> egui::Id {
    egui::Id::NULL.with(("notepadrs_editor", pane_id, doc_id))
}

#[allow(clippy::too_many_arguments)]
pub fn show_editor(
    pane_id: &'static str,
    doc: &mut Document,
    highlighter: &mut SyntaxHighlighter,
    dark_mode: bool,
    word_wrap: bool,
    show_line_numbers: bool,
    font_size: f32,
    search_matches: &[SearchMatch],
    active_match: Option<usize>,
    pending_cursor_select: &mut Option<(usize, usize)>,
    ui: &mut Ui,
) -> EditorRenderResult {
    let edit_id = editor_widget_id(pane_id, doc.id);

    let mut text_changed = false;
    let mut interacted = false;

    // Intercept Tab / Shift+Tab (block indent/unindent) and Enter (auto-indent) when this editor has focus.
    let has_focus = ui.memory(|mem| mem.has_focus(edit_id));
    if has_focus {
        let mut do_indent = false;
        let mut do_unindent = false;
        let mut do_auto_enter = false;

        ui.ctx().input_mut(|i| {
            if i.consume_key(Modifiers::SHIFT, Key::Tab) {
                do_unindent = true;
            } else if i.consume_key(Modifiers::NONE, Key::Tab) {
                do_indent = true;
            } else if i.consume_key(Modifiers::NONE, Key::Enter) {
                do_auto_enter = true;
            }
        });

        let active_range = doc
            .selection_char_range
            .unwrap_or((doc.cursor_char_index, doc.cursor_char_index));

        if do_indent {
            let (updated, new_range) = indent_text(&doc.content, active_range, TAB_WIDTH);
            doc.apply_edit(updated, Some(new_range.1));
            *pending_cursor_select = Some(new_range);
            text_changed = true;
            interacted = true;
        } else if do_unindent {
            let (updated, new_range) = unindent_text(&doc.content, active_range, TAB_WIDTH);
            if updated != doc.content {
                doc.apply_edit(updated, Some(new_range.1));
                *pending_cursor_select = Some(new_range);
                text_changed = true;
            }
            interacted = true;
        } else if do_auto_enter {
            let (updated, new_caret) = auto_indent_newline(&doc.content, active_range, TAB_WIDTH);
            doc.apply_edit(updated, Some(new_caret));
            *pending_cursor_select = Some((new_caret, new_caret));
            text_changed = true;
            interacted = true;
        }
    }

    // Apply any pending programmatic cursor/selection jump (from Find, Undo/Redo, Indent, Diagnostics, or Go to Line).
    let mut scroll_to_cursor = false;
    if let Some((start_char, end_char)) = pending_cursor_select.take() {
        let mut state = egui::TextEdit::load_state(ui.ctx(), edit_id).unwrap_or_default();
        let range = CCursorRange::two(CCursor::new(start_char), CCursor::new(end_char));
        state.cursor.set_char_range(Some(range));
        state.store(ui.ctx(), edit_id);
        ui.memory_mut(|mem| mem.request_focus(edit_id));
        doc.cursor_char_index = end_char;
        doc.selection_char_range = if start_char != end_char {
            Some((start_char.min(end_char), start_char.max(end_char)))
        } else {
            None
        };
        scroll_to_cursor = true;
    }

    let line_count = doc.content.bytes().filter(|&b| b == b'\n').count() + 1;
    let digits = line_count.to_string().len().max(3);
    let gutter_width = if show_line_numbers {
        (digits as f32) * (font_size * 0.62) + 20.0
    } else {
        0.0
    };

    let gutter_bg = if dark_mode {
        Color32::from_rgb(28, 31, 38)
    } else {
        Color32::from_rgb(242, 244, 248)
    };
    let gutter_border = if dark_mode {
        Color32::from_rgb(48, 53, 64)
    } else {
        Color32::from_rgb(214, 218, 226)
    };
    let gutter_text_color = if dark_mode {
        Color32::from_rgb(112, 120, 138)
    } else {
        Color32::from_rgb(130, 138, 152)
    };
    let gutter_active_text_color = if dark_mode {
        Color32::from_rgb(225, 230, 240)
    } else {
        Color32::from_rgb(35, 42, 54)
    };
    let gutter_active_bg = if dark_mode {
        Color32::from_rgb(42, 47, 58)
    } else {
        Color32::from_rgb(226, 232, 242)
    };

    let available_height = ui.available_height();
    let available_width = ui.available_width();
    let language = doc.language.clone();
    let bracket_pair = find_matching_bracket(&doc.content, doc.cursor_char_index);

    let scroll_area = if word_wrap {
        egui::ScrollArea::vertical()
    } else {
        egui::ScrollArea::both()
    };

    // Snapshot before TextEdit mutates doc.content so typing is captured in Document::undo.
    let pre_edit_content = doc.content.clone();
    let pre_edit_cursor = doc.cursor_char_index;

    scroll_area
        .id_salt(("notepadrs_editor_scroll", pane_id, doc.id))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let viewport_clip = ui.clip_rect();
            let editor_min_width = (available_width - gutter_width - 12.0).max(160.0);

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;

                // Reserve gutter strip on the left; paint aligned line numbers after TextEdit lays out the galley.
                let gutter_left_x = ui.cursor().min.x;
                if show_line_numbers {
                    ui.add_space(gutter_width);
                }

                let mut layouter = |ui: &Ui, buf: &dyn TextBuffer, wrap_width: f32| {
                    let effective_wrap = if word_wrap {
                        wrap_width.max(120.0)
                    } else {
                        f32::INFINITY
                    };
                    let job = highlighter.layout_job(
                        buf.as_str(),
                        &language,
                        dark_mode,
                        font_size,
                        effective_wrap,
                        search_matches,
                        active_match,
                        bracket_pair,
                    );
                    ui.painter().layout_job(job)
                };

                let text_edit = egui::TextEdit::multiline(&mut doc.content)
                    .id(edit_id)
                    .font(FontId::monospace(font_size))
                    .code_editor()
                    .lock_focus(true)
                    .frame(egui::Frame::NONE)
                    .margin(Vec2::new(8.0, 6.0))
                    .desired_width(if word_wrap {
                        editor_min_width
                    } else {
                        editor_min_width.max(1200.0)
                    })
                    .min_size(Vec2::new(editor_min_width, available_height))
                    .layouter(&mut layouter);

                let output = text_edit.show(ui);

                if output.response.changed() {
                    if doc.content != pre_edit_content {
                        doc.undo
                            .push_typing_snapshot(pre_edit_content, pre_edit_cursor);
                        doc.revision = doc.revision.wrapping_add(1);
                    }
                    text_changed = true;
                }
                if output.response.clicked() || output.response.gained_focus() || text_changed {
                    interacted = true;
                }

                // Track live cursor & selection state for the status bar.
                if let Some(range) = output.cursor_range {
                    let primary: usize = range.primary.index.into();
                    let secondary: usize = range.secondary.index.into();
                    doc.cursor_char_index = primary;
                    if primary != secondary {
                        doc.selection_char_range =
                            Some((primary.min(secondary), primary.max(secondary)));
                    } else {
                        doc.selection_char_range = None;
                    }

                    if scroll_to_cursor {
                        let cursor_pos = output.galley.pos_from_cursor(range.primary);
                        let target_rect = Rect::from_min_size(
                            Pos2::new(
                                output.galley_pos.x + cursor_pos.min.x,
                                output.galley_pos.y + cursor_pos.min.y,
                            ),
                            Vec2::new(4.0, (cursor_pos.height() + 40.0).max(60.0)),
                        );
                        ui.scroll_to_rect(target_rect, Some(egui::Align::Center));
                    }
                }

                // Paint pixel-aligned line numbers in the reserved gutter column.
                if show_line_numbers {
                    let editor_rect = output.response.rect;
                    let gutter_rect = Rect::from_min_max(
                        Pos2::new(gutter_left_x, editor_rect.top()),
                        Pos2::new(
                            gutter_left_x + gutter_width,
                            editor_rect
                                .bottom()
                                .max(editor_rect.top() + available_height),
                        ),
                    );

                    let painter = ui.painter();
                    painter.rect_filled(gutter_rect, 0.0, gutter_bg);
                    painter.line_segment(
                        [
                            Pos2::new(gutter_rect.right() - 0.5, gutter_rect.top()),
                            Pos2::new(gutter_rect.right() - 0.5, gutter_rect.bottom()),
                        ],
                        Stroke::new(1.0, gutter_border),
                    );

                    let (active_line, _) =
                        char_index_to_line_col(&doc.content, doc.cursor_char_index);
                    let gutter_font = FontId::monospace((font_size * 0.92).max(10.0));
                    let clip_min_y = viewport_clip.top() - font_size * 2.0;
                    let clip_max_y = viewport_clip.bottom() + font_size * 2.0;

                    let mut logical_line = 1usize;
                    let mut is_first_row_of_line = true;

                    for placed_row in &output.galley.rows {
                        let row_y = output.galley_pos.y + placed_row.pos.y;
                        let row_h = placed_row.rect().height().max(font_size);

                        if is_first_row_of_line
                            && row_y + row_h >= clip_min_y
                            && row_y <= clip_max_y
                        {
                            let is_active = logical_line == active_line;
                            if is_active {
                                let hi_rect = Rect::from_min_max(
                                    Pos2::new(gutter_rect.left(), row_y),
                                    Pos2::new(gutter_rect.right() - 1.0, row_y + row_h),
                                );
                                painter.rect_filled(hi_rect, 0.0, gutter_active_bg);
                            }

                            let text_pos =
                                Pos2::new(gutter_rect.right() - 8.0, row_y + row_h * 0.5);
                            painter.text(
                                text_pos,
                                Align2::RIGHT_CENTER,
                                logical_line.to_string(),
                                gutter_font.clone(),
                                if is_active {
                                    gutter_active_text_color
                                } else {
                                    gutter_text_color
                                },
                            );
                        }

                        if placed_row.ends_with_newline {
                            logical_line += 1;
                            is_first_row_of_line = true;
                        } else {
                            is_first_row_of_line = false;
                        }
                    }
                }
            });
        });

    EditorRenderResult {
        text_changed,
        interacted,
    }
}
