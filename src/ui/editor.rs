use egui::text::{CCursor, CCursorRange};
use egui::{
    Align2, Color32, FontFamily, FontId, Key, Modifiers, Pos2, Rect, Stroke, TextBuffer, Ui, Vec2,
};

use crate::document::{
    auto_indent_newline, find_matching_bracket_at_byte, indent_text, move_lines_down,
    move_lines_up, toggle_line_comment, unindent_text, Document,
};
use crate::search::SearchMatch;
use crate::syntax::SyntaxHighlighter;

pub struct EditorRenderResult {
    pub text_changed: bool,
    pub interacted: bool,
    pub bookmark_toggled: bool,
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
    syntax_theme: &str,
    font_family: FontFamily,
    word_wrap: bool,
    show_line_numbers: bool,
    show_whitespace: bool,
    font_size: f32,
    tab_width: usize,
    insert_spaces: bool,
    search_matches: &[SearchMatch],
    active_match: Option<usize>,
    pending_cursor_select: &mut Option<(usize, usize)>,
    ui: &mut Ui,
) -> EditorRenderResult {
    let edit_id = editor_widget_id(pane_id, doc.id);
    let effective_tab_width = tab_width.clamp(1, 16);

    let mut text_changed = false;
    let mut interacted = false;
    let mut bookmark_toggled = false;

    // Intercept Tab/Shift+Tab, Enter auto-indent, Alt+Up/Down move lines, and Ctrl+/ toggle comment.
    let has_focus = ui.memory(|mem| mem.has_focus(edit_id));
    if has_focus {
        let mut do_indent = false;
        let mut do_unindent = false;
        let mut do_auto_enter = false;
        let mut do_move_up = false;
        let mut do_move_down = false;
        let mut do_toggle_comment = false;

        ui.ctx().input_mut(|i| {
            if i.consume_key(Modifiers::SHIFT, Key::Tab) {
                do_unindent = true;
            } else if i.consume_key(Modifiers::NONE, Key::Tab) {
                do_indent = true;
            } else if i.consume_key(Modifiers::NONE, Key::Enter) {
                do_auto_enter = true;
            } else if i.consume_key(Modifiers::ALT, Key::ArrowUp) {
                do_move_up = true;
            } else if i.consume_key(Modifiers::ALT, Key::ArrowDown) {
                do_move_down = true;
            } else if i.consume_key(Modifiers::COMMAND, Key::Slash) {
                do_toggle_comment = true;
            }
        });

        let active_range = doc
            .selection_char_range
            .unwrap_or((doc.cursor_char_index, doc.cursor_char_index));

        if do_indent {
            let (updated, new_range) = indent_text(
                &doc.content,
                active_range,
                effective_tab_width,
                insert_spaces,
            );
            doc.apply_edit(updated, Some(new_range.1));
            *pending_cursor_select = Some(new_range);
            text_changed = true;
            interacted = true;
        } else if do_unindent {
            let (updated, new_range) =
                unindent_text(&doc.content, active_range, effective_tab_width);
            if updated != doc.content {
                doc.apply_edit(updated, Some(new_range.1));
                *pending_cursor_select = Some(new_range);
                text_changed = true;
            }
            interacted = true;
        } else if do_auto_enter {
            let (updated, new_caret) = auto_indent_newline(
                &doc.content,
                active_range,
                effective_tab_width,
                insert_spaces,
            );
            doc.apply_edit(updated, Some(new_caret));
            *pending_cursor_select = Some((new_caret, new_caret));
            text_changed = true;
            interacted = true;
        } else if do_move_up {
            let (updated, new_range) = move_lines_up(&doc.content, active_range);
            if updated != doc.content {
                doc.apply_edit(updated, Some(new_range.1));
                *pending_cursor_select = Some(new_range);
                text_changed = true;
            }
            interacted = true;
        } else if do_move_down {
            let (updated, new_range) = move_lines_down(&doc.content, active_range);
            if updated != doc.content {
                doc.apply_edit(updated, Some(new_range.1));
                *pending_cursor_select = Some(new_range);
                text_changed = true;
            }
            interacted = true;
        } else if do_toggle_comment {
            let (updated, new_range) =
                toggle_line_comment(&doc.content, active_range, &doc.language);
            if updated != doc.content {
                doc.apply_edit(updated, Some(new_range.1));
                *pending_cursor_select = Some(new_range);
                text_changed = true;
            }
            interacted = true;
        }
    }

    // Apply any pending programmatic cursor/selection jump (from Find, Undo/Redo, Indent, Bookmarks, Diagnostics, or Go to Line).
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

    let line_count = doc.line_count();
    let digits = line_count.to_string().len().max(3);
    let gutter_width = if show_line_numbers {
        (digits as f32) * (font_size * 0.62) + 26.0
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
    let bookmark_color = Color32::from_rgb(76, 154, 240);

    let available_height = ui.available_height();
    let available_width = ui.available_width();
    let language = doc.language.clone();
    let doc_revision = doc.revision;
    let cursor_byte = doc.char_to_byte(doc.cursor_char_index);
    let bracket_pair = find_matching_bracket_at_byte(&doc.content, cursor_byte);

    let scroll_area = if word_wrap {
        egui::ScrollArea::vertical()
    } else {
        egui::ScrollArea::both()
    };

    // Only clone `doc.content` for undo snapshotting on frames where `TextEdit` could actually
    // mutate text (avoids multi-megabyte allocations on every scroll/hover/idle frame).
    let might_edit = (has_focus || scroll_to_cursor)
        && ui.ctx().input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Text(_)
                        | egui::Event::Paste(_)
                        | egui::Event::Cut
                        | egui::Event::Ime(_)
                        | egui::Event::Key { pressed: true, .. }
                )
            })
        });
    let pre_edit_content = might_edit.then(|| doc.content.clone());
    let pre_edit_cursor = doc.cursor_char_index;
    // On non-editing frames, `doc_revision` is authoritative for O(1) large-file cache keying;
    // on editing frames, bypass revision-only hashing so same-length edits never render stale text.
    let cache_revision = if might_edit { None } else { Some(doc_revision) };

    scroll_area
        .id_salt(("notepadrs_editor_scroll", pane_id, doc.id))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let viewport_clip = ui.clip_rect();
            let editor_min_width = (available_width - gutter_width - 12.0).max(160.0);

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;

                // Reserve gutter strip on the left; paint aligned line numbers & bookmarks after TextEdit lays out the galley.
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
                    let job = highlighter.layout_job_with_options(
                        buf.as_str(),
                        cache_revision,
                        &language,
                        dark_mode,
                        syntax_theme,
                        font_family.clone(),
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
                    .font(FontId::new(font_size, font_family.clone()))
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
                    if let Some(prev) = pre_edit_content {
                        if doc.content != prev {
                            doc.undo.push_typing_snapshot(prev, pre_edit_cursor);
                        }
                    }
                    doc.revision = doc.revision.wrapping_add(1);
                    doc.sync_rope();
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

                // Paint pixel-aligned line numbers + clickable bookmark indicators in the gutter.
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

                    // Detect primary click inside the gutter to toggle a line bookmark.
                    let gutter_click_pos = ui.input(|i| {
                        if i.pointer.primary_clicked() {
                            i.pointer
                                .interact_pos()
                                .filter(|p| gutter_rect.contains(*p))
                        } else {
                            None
                        }
                    });
                    let mut clicked_line: Option<usize> = None;

                    let painter = ui.painter();
                    painter.rect_filled(gutter_rect, 0.0, gutter_bg);
                    painter.line_segment(
                        [
                            Pos2::new(gutter_rect.right() - 0.5, gutter_rect.top()),
                            Pos2::new(gutter_rect.right() - 0.5, gutter_rect.bottom()),
                        ],
                        Stroke::new(1.0, gutter_border),
                    );

                    let (active_line, _) = doc.char_to_line_col(doc.cursor_char_index);
                    let gutter_font = FontId::monospace((font_size * 0.92).max(10.0));
                    let clip_min_y = viewport_clip.top() - font_size * 2.0;
                    let clip_max_y = viewport_clip.bottom() + font_size * 2.0;

                    let mut logical_line = 1usize;
                    let mut is_first_row_of_line = true;

                    for placed_row in &output.galley.rows {
                        let row_y = output.galley_pos.y + placed_row.pos.y;
                        if row_y > clip_max_y {
                            break;
                        }
                        let row_h = placed_row.rect().height().max(font_size);

                        if is_first_row_of_line && row_y + row_h >= clip_min_y {
                            if let Some(pos) = gutter_click_pos {
                                if pos.y >= row_y && pos.y < row_y + row_h {
                                    clicked_line = Some(logical_line);
                                }
                            }

                            let is_active = logical_line == active_line;
                            if is_active {
                                let hi_rect = Rect::from_min_max(
                                    Pos2::new(gutter_rect.left(), row_y),
                                    Pos2::new(gutter_rect.right() - 1.0, row_y + row_h),
                                );
                                painter.rect_filled(hi_rect, 0.0, gutter_active_bg);
                            }

                            // Notepad++-style blue circle marker for bookmarked lines.
                            if doc.bookmarks.contains(&logical_line) {
                                let center =
                                    Pos2::new(gutter_rect.left() + 8.0, row_y + row_h * 0.5);
                                let radius = (font_size * 0.28).clamp(3.2, 5.2);
                                painter.circle_filled(center, radius, bookmark_color);
                            }

                            let text_pos =
                                Pos2::new(gutter_rect.right() - 7.0, row_y + row_h * 0.5);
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

                    if let Some(line) = clicked_line {
                        doc.toggle_bookmark(line);
                        bookmark_toggled = true;
                        interacted = true;
                    }
                }

                // Paint subtle whitespace (space dots, tab arrows) and EOL markers on visible rows only.
                if show_whitespace {
                    let painter = ui.painter().with_clip_rect(viewport_clip);
                    let clip_min_y = viewport_clip.top() - font_size * 2.0;
                    let clip_max_y = viewport_clip.bottom() + font_size * 2.0;
                    let ws_color = if dark_mode {
                        Color32::from_rgba_unmultiplied(138, 152, 178, 110)
                    } else {
                        Color32::from_rgba_unmultiplied(110, 124, 148, 130)
                    };
                    let eol_bg = if dark_mode {
                        Color32::from_rgba_unmultiplied(80, 92, 114, 70)
                    } else {
                        Color32::from_rgba_unmultiplied(165, 178, 198, 95)
                    };
                    let eol_text = if dark_mode {
                        Color32::from_rgba_unmultiplied(168, 180, 202, 150)
                    } else {
                        Color32::from_rgba_unmultiplied(78, 88, 108, 175)
                    };
                    let ws_font = FontId::monospace((font_size * 0.85).max(9.0));
                    let eol_font = FontId::monospace((font_size * 0.65).max(8.0));
                    let eol_label = doc.line_ending.short_label();
                    let dot_radius = (font_size * 0.08).clamp(1.1, 2.0);

                    for placed_row in &output.galley.rows {
                        let row_y = output.galley_pos.y + placed_row.pos.y;
                        if row_y > clip_max_y {
                            break;
                        }
                        let row_rect = placed_row.rect();
                        let row_h = row_rect.height().max(font_size);
                        if row_y + row_h < clip_min_y {
                            continue;
                        }

                        let row_origin_x = output.galley_pos.x + placed_row.pos.x;
                        let center_y = row_y + row_h * 0.5;

                        for glyph in &placed_row.glyphs {
                            if glyph.chr == ' ' {
                                let cx = row_origin_x + glyph.pos.x + glyph.advance_width * 0.5;
                                painter.circle_filled(
                                    Pos2::new(cx, center_y),
                                    dot_radius,
                                    ws_color,
                                );
                            } else if glyph.chr == '\t' {
                                let tx = row_origin_x + glyph.pos.x + 2.0;
                                painter.text(
                                    Pos2::new(tx, center_y),
                                    Align2::LEFT_CENTER,
                                    "→",
                                    ws_font.clone(),
                                    ws_color,
                                );
                            }
                        }

                        if placed_row.ends_with_newline {
                            let badge_x = output.galley_pos.x + row_rect.max.x + 4.0;
                            let badge_w = (eol_label.len() as f32) * (font_size * 0.44) + 6.0;
                            let badge_h = (font_size * 0.85).max(11.0);
                            let badge_rect = Rect::from_min_size(
                                Pos2::new(badge_x, center_y - badge_h * 0.5),
                                Vec2::new(badge_w, badge_h),
                            );
                            painter.rect_filled(badge_rect, 2.0, eol_bg);
                            painter.text(
                                badge_rect.center(),
                                Align2::CENTER_CENTER,
                                eol_label,
                                eol_font.clone(),
                                eol_text,
                            );
                        }
                    }
                }
            });
        });

    EditorRenderResult {
        text_changed,
        interacted,
        bookmark_toggled,
    }
}
