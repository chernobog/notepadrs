use egui::text::LayoutJob;
use egui::{Color32, CornerRadius, FontId, Frame, Margin, RichText, Stroke, TextFormat, Ui};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::syntax::SyntaxHighlighter;

/// Actions returned from interactive Markdown preview elements.
#[derive(Debug, Clone)]
pub enum MarkdownPreviewAction {
    /// User clicked the N-th (0-based) GFM task list checkbox to toggle `[ ]` <-> `[x]`.
    ToggleTaskCheckbox(usize),
}

/// Renders live GFM Markdown preview inside a scrollable pane using `pulldown-cmark`.
pub fn show_markdown_preview(
    markdown: &str,
    highlighter: &mut SyntaxHighlighter,
    dark_mode: bool,
    syntax_theme: &str,
    base_font_size: f32,
    ui: &mut Ui,
) -> Option<MarkdownPreviewAction> {
    let mut action = None;

    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_SMART_PUNCTUATION;
    let parser = Parser::new_ext(markdown, options);

    let text_color = if dark_mode {
        Color32::from_rgb(224, 228, 236)
    } else {
        Color32::from_rgb(32, 36, 44)
    };
    let heading_color = if dark_mode {
        Color32::from_rgb(245, 248, 255)
    } else {
        Color32::from_rgb(18, 24, 34)
    };
    let link_color = if dark_mode {
        Color32::from_rgb(110, 178, 250)
    } else {
        Color32::from_rgb(24, 102, 198)
    };
    let code_bg = if dark_mode {
        Color32::from_rgb(36, 41, 52)
    } else {
        Color32::from_rgb(238, 241, 247)
    };
    let code_border = if dark_mode {
        Color32::from_rgb(58, 65, 80)
    } else {
        Color32::from_rgb(210, 215, 225)
    };
    let quote_bg = if dark_mode {
        Color32::from_rgba_unmultiplied(80, 105, 145, 28)
    } else {
        Color32::from_rgb(244, 247, 252)
    };
    let quote_bar = if dark_mode {
        Color32::from_rgb(92, 168, 128)
    } else {
        Color32::from_rgb(46, 139, 87)
    };

    egui::ScrollArea::vertical()
        .id_salt("notepadrs_markdown_preview_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(16, 12))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;

                    let mut renderer = PreviewRenderer {
                        highlighter,
                        dark_mode,
                        syntax_theme,
                        base_font_size,
                        text_color,
                        heading_color,
                        link_color,
                        code_bg,
                        code_border,
                        quote_bg,
                        quote_bar,
                        action: &mut action,
                        task_index: 0,
                        code_block_index: 0,
                        table_index: 0,
                        inline_buf: LayoutJob::default(),
                        bold: false,
                        italic: false,
                        strike: false,
                        link_url: None,
                        heading_level: None,
                        in_code_block: false,
                        code_block_lang: String::new(),
                        code_block_buf: String::new(),
                        blockquote_depth: 0,
                        list_stack: Vec::new(),
                        pending_list_prefix: None,
                        pending_task: None,
                        in_table: false,
                        in_table_head: false,
                        table_rows: Vec::new(),
                        current_row: Vec::new(),
                        current_cell: String::new(),
                    };

                    for event in parser {
                        renderer.handle_event(event, ui);
                    }
                    renderer.flush_inline(ui);
                });
        });

    action
}

struct PreviewRenderer<'a> {
    highlighter: &'a mut SyntaxHighlighter,
    dark_mode: bool,
    syntax_theme: &'a str,
    base_font_size: f32,
    text_color: Color32,
    heading_color: Color32,
    link_color: Color32,
    code_bg: Color32,
    code_border: Color32,
    quote_bg: Color32,
    quote_bar: Color32,
    action: &'a mut Option<MarkdownPreviewAction>,
    task_index: usize,
    code_block_index: usize,
    table_index: usize,

    inline_buf: LayoutJob,
    bold: bool,
    italic: bool,
    strike: bool,
    link_url: Option<String>,
    heading_level: Option<HeadingLevel>,

    in_code_block: bool,
    code_block_lang: String,
    code_block_buf: String,

    blockquote_depth: usize,
    /// `None` = unordered bullet, `Some(next_number)` = ordered list.
    list_stack: Vec<Option<u64>>,
    pending_list_prefix: Option<String>,
    pending_task: Option<(usize, bool)>,

    in_table: bool,
    in_table_head: bool,
    table_rows: Vec<(bool, Vec<String>)>,
    current_row: Vec<String>,
    current_cell: String,
}

impl<'a> PreviewRenderer<'a> {
    fn handle_event(&mut self, event: Event<'_>, ui: &mut Ui) {
        match event {
            Event::Start(tag) => match tag {
                Tag::Heading { level, .. } => {
                    self.flush_inline(ui);
                    self.heading_level = Some(level);
                }
                Tag::Paragraph => {
                    self.flush_inline(ui);
                }
                Tag::BlockQuote(_) => {
                    self.flush_inline(ui);
                    self.blockquote_depth += 1;
                }
                Tag::CodeBlock(kind) => {
                    self.flush_inline(ui);
                    self.in_code_block = true;
                    self.code_block_buf.clear();
                    self.code_block_lang = match kind {
                        CodeBlockKind::Fenced(info) => {
                            info.split_whitespace().next().unwrap_or("").to_owned()
                        }
                        CodeBlockKind::Indented => String::new(),
                    };
                }
                Tag::List(start) => {
                    self.flush_inline(ui);
                    self.list_stack.push(start);
                }
                Tag::Item => {
                    self.flush_inline(ui);
                    let prefix = match self.list_stack.last_mut() {
                        Some(Some(num)) => {
                            let p = format!("{num}. ");
                            *num += 1;
                            p
                        }
                        _ => "• ".to_owned(),
                    };
                    self.pending_list_prefix = Some(prefix);
                    self.pending_task = None;
                }
                Tag::Emphasis => self.italic = true,
                Tag::Strong => self.bold = true,
                Tag::Strikethrough => self.strike = true,
                Tag::Link { dest_url, .. } => {
                    self.link_url = Some(dest_url.into_string());
                }
                Tag::Table(_) => {
                    self.flush_inline(ui);
                    self.in_table = true;
                    self.table_rows.clear();
                }
                Tag::TableHead => {
                    self.in_table_head = true;
                    self.current_row.clear();
                }
                Tag::TableRow => {
                    self.current_row.clear();
                }
                Tag::TableCell => {
                    self.current_cell.clear();
                }
                _ => {}
            },
            Event::End(tag_end) => match tag_end {
                TagEnd::Heading(level) => {
                    self.flush_inline(ui);
                    if matches!(level, HeadingLevel::H1 | HeadingLevel::H2) {
                        ui.separator();
                    }
                    self.heading_level = None;
                }
                TagEnd::Paragraph => {
                    self.flush_inline(ui);
                    ui.add_space(2.0);
                }
                TagEnd::BlockQuote(_) => {
                    self.flush_inline(ui);
                    self.blockquote_depth = self.blockquote_depth.saturating_sub(1);
                }
                TagEnd::CodeBlock => {
                    self.render_code_block(ui);
                    self.in_code_block = false;
                    self.code_block_buf.clear();
                    self.code_block_lang.clear();
                }
                TagEnd::List(_) => {
                    self.flush_inline(ui);
                    self.list_stack.pop();
                    ui.add_space(2.0);
                }
                TagEnd::Item => {
                    self.flush_inline(ui);
                }
                TagEnd::Emphasis => self.italic = false,
                TagEnd::Strong => self.bold = false,
                TagEnd::Strikethrough => self.strike = false,
                TagEnd::Link => {
                    self.link_url = None;
                }
                TagEnd::TableCell => {
                    let cell = std::mem::take(&mut self.current_cell);
                    self.current_row.push(cell);
                }
                TagEnd::TableHead => {
                    let row = std::mem::take(&mut self.current_row);
                    if !row.is_empty() {
                        self.table_rows.push((true, row));
                    }
                    self.in_table_head = false;
                }
                TagEnd::TableRow => {
                    let row = std::mem::take(&mut self.current_row);
                    if !row.is_empty() {
                        self.table_rows.push((false, row));
                    }
                }
                TagEnd::Table => {
                    self.render_table(ui);
                    self.in_table = false;
                    self.table_rows.clear();
                }
                _ => {}
            },
            Event::Text(text) => {
                if self.in_code_block {
                    self.code_block_buf.push_str(&text);
                } else if self.in_table {
                    self.current_cell.push_str(&text);
                } else {
                    let fmt = self.current_text_format();
                    self.inline_buf.append(&text, 0.0, fmt);
                }
            }
            Event::Code(code) => {
                if self.in_table {
                    self.current_cell.push_str(&code);
                } else {
                    let mut fmt = TextFormat::simple(
                        FontId::monospace((self.current_font_size() * 0.92).max(11.0)),
                        self.text_color,
                    );
                    fmt.background = self.code_bg;
                    self.inline_buf.append(&format!(" {code} "), 0.0, fmt);
                }
            }
            Event::SoftBreak => {
                if self.in_table {
                    self.current_cell.push(' ');
                } else {
                    let fmt = self.current_text_format();
                    self.inline_buf.append(" ", 0.0, fmt);
                }
            }
            Event::HardBreak => {
                if self.in_table {
                    self.current_cell.push('\n');
                } else {
                    let fmt = self.current_text_format();
                    self.inline_buf.append("\n", 0.0, fmt);
                }
            }
            Event::Rule => {
                self.flush_inline(ui);
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(4.0);
            }
            Event::TaskListMarker(checked) => {
                let idx = self.task_index;
                self.task_index += 1;
                self.pending_task = Some((idx, checked));
                // Replace bullet with interactive checkbox.
                self.pending_list_prefix = None;
            }
            _ => {}
        }
    }

    fn current_font_size(&self) -> f32 {
        match self.heading_level {
            Some(HeadingLevel::H1) => self.base_font_size * 1.75,
            Some(HeadingLevel::H2) => self.base_font_size * 1.45,
            Some(HeadingLevel::H3) => self.base_font_size * 1.25,
            Some(HeadingLevel::H4) => self.base_font_size * 1.12,
            Some(HeadingLevel::H5 | HeadingLevel::H6) => self.base_font_size * 1.02,
            None => self.base_font_size,
        }
    }

    fn current_text_format(&self) -> TextFormat {
        let size = self.current_font_size();
        let color = if self.link_url.is_some() {
            self.link_color
        } else if self.heading_level.is_some() || self.bold {
            self.heading_color
        } else {
            self.text_color
        };

        let mut fmt = TextFormat {
            font_id: FontId::proportional(size),
            color,
            italics: self.italic,
            ..Default::default()
        };
        if self.strike {
            fmt.strikethrough = Stroke::new(1.2, color);
        }
        if self.link_url.is_some() {
            fmt.underline = Stroke::new(1.0, color);
        }
        fmt
    }

    fn flush_inline(&mut self, ui: &mut Ui) {
        if self.inline_buf.text.is_empty() && self.pending_task.is_none() {
            return;
        }

        let job = std::mem::take(&mut self.inline_buf);
        let indent = (self.list_stack.len().saturating_sub(1) as f32) * 18.0;
        let prefix = self.pending_list_prefix.take();
        let task = self.pending_task.take();

        let render_content = |ui: &mut Ui| {
            ui.horizontal_wrapped(|ui| {
                if indent > 0.0 {
                    ui.add_space(indent);
                }
                if let Some((task_idx, mut checked)) = task {
                    if ui.checkbox(&mut checked, "").changed() {
                        *self.action = Some(MarkdownPreviewAction::ToggleTaskCheckbox(task_idx));
                    }
                } else if let Some(p) = prefix {
                    ui.label(
                        RichText::new(p)
                            .size(self.base_font_size)
                            .color(self.text_color),
                    );
                }
                ui.label(job);
            });
        };

        if self.blockquote_depth > 0 {
            let quote_bg = self.quote_bg;
            let quote_bar = self.quote_bar;
            let resp = Frame::new()
                .fill(quote_bg)
                .inner_margin(Margin {
                    left: 12,
                    right: 8,
                    top: 6,
                    bottom: 6,
                })
                .corner_radius(CornerRadius::same(3))
                .show(ui, |ui| {
                    render_content(ui);
                });
            let rect = resp.response.rect;
            ui.painter().rect_filled(
                egui::Rect::from_min_max(
                    rect.left_top(),
                    egui::pos2(rect.left() + 3.0, rect.bottom()),
                ),
                1.0,
                quote_bar,
            );
        } else {
            render_content(ui);
        }
    }

    fn render_code_block(&mut self, ui: &mut Ui) {
        let block_idx = self.code_block_index;
        self.code_block_index += 1;

        let lang = if self.code_block_lang.is_empty() {
            "Plain Text".to_owned()
        } else {
            let fake_path = format!("snippet.{}", self.code_block_lang);
            self.highlighter
                .detect_language(Some(std::path::Path::new(&fake_path)), "")
        };

        let code = self.code_block_buf.trim_end_matches('\n');
        let code_font = (self.base_font_size * 0.92).max(11.0);
        let job = self.highlighter.layout_job_with_options(
            code,
            None,
            &lang,
            self.dark_mode,
            self.syntax_theme,
            egui::FontFamily::Monospace,
            code_font,
            f32::INFINITY,
            &[],
            None,
            None,
        );

        Frame::new()
            .fill(self.code_bg)
            .stroke(Stroke::new(1.0, self.code_border))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt(("md_code_block", block_idx))
                    .show(ui, |ui| {
                        ui.label(job);
                    });
            });
    }

    fn render_table(&mut self, ui: &mut Ui) {
        if self.table_rows.is_empty() {
            return;
        }
        let tbl_idx = self.table_index;
        self.table_index += 1;

        let header_bg = self.code_bg;
        let border = self.code_border;
        let text_color = self.text_color;
        let heading_color = self.heading_color;
        let size = self.base_font_size * 0.94;

        Frame::new()
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::same(6))
            .show(ui, |ui| {
                egui::Grid::new(("md_table", tbl_idx))
                    .striped(true)
                    .spacing([14.0, 6.0])
                    .show(ui, |ui| {
                        for (is_header, cells) in &self.table_rows {
                            for cell in cells {
                                if *is_header {
                                    Frame::new()
                                        .fill(header_bg)
                                        .inner_margin(Margin::symmetric(4, 2))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(cell)
                                                    .strong()
                                                    .size(size)
                                                    .color(heading_color),
                                            );
                                        });
                                } else {
                                    ui.label(RichText::new(cell).size(size).color(text_color));
                                }
                            }
                            ui.end_row();
                        }
                    });
            });
    }
}

/// Toggles the `target_idx`-th (0-based) Markdown task list checkbox (`- [ ]` <-> `- [x]`) in `markdown`.
pub fn toggle_markdown_task_checkbox(markdown: &str, target_idx: usize) -> Option<String> {
    let mut seen = 0usize;
    let mut out = String::with_capacity(markdown.len());
    let mut toggled = false;

    for (line_idx, line) in markdown.split('\n').enumerate() {
        if line_idx > 0 {
            out.push('\n');
        }
        if !toggled {
            if let Some(replaced) = try_toggle_task_line(line, &mut seen, target_idx) {
                out.push_str(&replaced);
                toggled = true;
                continue;
            }
        }
        out.push_str(line);
    }

    if toggled {
        Some(out)
    } else {
        None
    }
}

fn try_toggle_task_line(line: &str, seen: &mut usize, target_idx: usize) -> Option<String> {
    let trimmed_start = line.trim_start();
    let indent_len = line.len() - trimmed_start.len();

    // Support `- [ ]`, `* [ ]`, `+ [ ]`, and `1. [ ]`.
    let after_marker = if let Some(rest) = trimmed_start
        .strip_prefix("- ")
        .or_else(|| trimmed_start.strip_prefix("* "))
        .or_else(|| trimmed_start.strip_prefix("+ "))
    {
        rest
    } else {
        let digits_end = trimmed_start
            .bytes()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits_end == 0 {
            return None;
        }
        let after_digits = &trimmed_start[digits_end..];
        after_digits
            .strip_prefix(". ")
            .or_else(|| after_digits.strip_prefix(") "))?
    };

    let (new_box, rest) = if let Some(rest) = after_marker.strip_prefix("[ ]") {
        ("[x]", rest)
    } else {
        let rest = after_marker
            .strip_prefix("[x]")
            .or_else(|| after_marker.strip_prefix("[X]"))?;
        ("[ ]", rest)
    };

    let current = *seen;
    *seen += 1;
    if current != target_idx {
        return None;
    }

    let marker_len = line.len() - after_marker.len();
    let _ = indent_len;
    Some(format!("{}{}{}", &line[..marker_len], new_box, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggles_nth_markdown_checkbox_cleanly() {
        let md = "# Tasks\n- [ ] First\n- [x] Second\n  * [ ] Nested third\n";
        let after_first = toggle_markdown_task_checkbox(md, 0).unwrap();
        assert_eq!(
            after_first,
            "# Tasks\n- [x] First\n- [x] Second\n  * [ ] Nested third\n"
        );
        let after_second = toggle_markdown_task_checkbox(&after_first, 1).unwrap();
        assert_eq!(
            after_second,
            "# Tasks\n- [x] First\n- [ ] Second\n  * [ ] Nested third\n"
        );
        let after_third = toggle_markdown_task_checkbox(&after_second, 2).unwrap();
        assert_eq!(
            after_third,
            "# Tasks\n- [x] First\n- [ ] Second\n  * [x] Nested third\n"
        );
        assert!(toggle_markdown_task_checkbox(md, 5).is_none());
    }
}
