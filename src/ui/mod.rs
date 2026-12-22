pub mod editor;
pub mod find_bar;
pub mod menu_bar;
pub mod status_bar;
pub mod tab_bar;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Key, Modifiers, ViewportCommand};

use crate::document::{
    char_to_byte_index, line_to_char_index, Document, LineEnding, TextEncoding,
};
use crate::search::{find_all, next_match_index, replace_all, replace_match};
use crate::session::{AppSettings, SessionStore};
use crate::syntax::SyntaxHighlighter;

use editor::show_editor;
use find_bar::{show_find_bar, FindAction, FindPanelState};
use menu_bar::{show_menu_bar, MenuAction};
use status_bar::{show_status_bar, StatusAction};
use tab_bar::{show_tab_bar, TabAction};

const MIN_FONT_SIZE: f32 = 9.0;
const MAX_FONT_SIZE: f32 = 36.0;
const DEFAULT_FONT_SIZE: f32 = 14.0;
const SESSION_DEBOUNCE: Duration = Duration::from_millis(1200);
const NOTICE_DURATION: Duration = Duration::from_secs(4);

pub struct RustpadApp {
    pub documents: Vec<Document>,
    pub active_tab: usize,
    pub next_tab_id: u64,
    pub next_untitled_number: usize,
    pub settings: AppSettings,
    pub session_store: SessionStore,
    pub highlighter: SyntaxHighlighter,
    pub find_state: FindPanelState,

    session_dirty: bool,
    last_change_at: Option<Instant>,
    pending_cursor_select: Option<(usize, usize)>,
    goto_line_open: bool,
    goto_line_input: String,
    focus_goto_input: bool,
    close_confirm_tab: Option<usize>,
    status_notice: Option<(String, Instant)>,
    last_window_title: String,
    applied_dark_mode: Option<bool>,
}

impl RustpadApp {
    /// Initializes the app, restoring any previous Notepad++-style session and opening CLI files.
    pub fn new(initial_files: Vec<PathBuf>, session_store: SessionStore) -> Self {
        let highlighter = SyntaxHighlighter::new();

        let (documents, active_tab, next_tab_id, next_untitled_number, settings) =
            if let Some(restored) = session_store.load() {
                (
                    restored.documents,
                    restored.active_tab,
                    restored.next_tab_id,
                    restored.next_untitled_number,
                    restored.settings,
                )
            } else {
                let first = Document::new_untitled(1, 1);
                (vec![first], 0, 2, 2, AppSettings::default())
            };

        let mut app = Self {
            documents,
            active_tab,
            next_tab_id,
            next_untitled_number,
            settings,
            session_store,
            highlighter,
            find_state: FindPanelState::default(),
            session_dirty: false,
            last_change_at: None,
            pending_cursor_select: None,
            goto_line_open: false,
            goto_line_input: String::new(),
            focus_goto_input: false,
            close_confirm_tab: None,
            status_notice: None,
            last_window_title: String::new(),
            applied_dark_mode: None,
        };

        for path in initial_files {
            app.open_path(path);
        }

        app
    }

    pub fn active_doc(&self) -> &Document {
        &self.documents[self.active_tab]
    }

    pub fn active_doc_mut(&mut self) -> &mut Document {
        &mut self.documents[self.active_tab]
    }

    fn set_notice(&mut self, msg: impl Into<String>) {
        self.status_notice = Some((msg.into(), Instant::now()));
    }

    fn current_notice(&mut self) -> Option<&str> {
        if let Some((_, ts)) = &self.status_notice {
            if ts.elapsed() > NOTICE_DURATION {
                self.status_notice = None;
            }
        }
        self.status_notice.as_ref().map(|(s, _)| s.as_str())
    }

    fn mark_session_dirty(&mut self) {
        self.session_dirty = true;
        self.last_change_at = Some(Instant::now());
    }

    pub fn save_session_now(&mut self) {
        let _ = self.session_store.save(
            &self.documents,
            self.active_tab,
            self.next_tab_id,
            self.next_untitled_number,
            &self.settings,
        );
        self.session_dirty = false;
        self.last_change_at = None;
    }

    fn maybe_autosave_session(&mut self) {
        if self.session_dirty {
            if let Some(ts) = self.last_change_at {
                if ts.elapsed() >= SESSION_DEBOUNCE {
                    self.save_session_now();
                }
            }
        }
    }

    pub fn new_tab(&mut self) {
        let doc = Document::new_untitled(self.next_tab_id, self.next_untitled_number);
        self.next_tab_id += 1;
        self.next_untitled_number += 1;
        self.documents.push(doc);
        self.active_tab = self.documents.len() - 1;
        self.refresh_search();
        self.save_session_now();
    }

    pub fn open_files_dialog(&mut self) {
        if let Some(paths) = rfd::FileDialog::new().pick_files() {
            for path in paths {
                self.open_path(path);
            }
        }
    }

    pub fn open_path(&mut self, path: PathBuf) {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());

        // If already open, switch to that tab.
        if let Some(existing_idx) = self.documents.iter().position(|d| {
            d.path
                .as_ref()
                .map(|p| p.canonicalize().unwrap_or_else(|_| p.clone()) == canonical)
                .unwrap_or(false)
        }) {
            self.active_tab = existing_idx;
            self.refresh_search();
            self.save_session_now();
            return;
        }

        let first_line_hint = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| s.lines().next().map(str::to_owned))
            .unwrap_or_default();
        let lang = self
            .highlighter
            .detect_language(Some(&path), &first_line_hint);

        match Document::open_from_path(self.next_tab_id, path.clone(), lang) {
            Ok(doc) => {
                self.next_tab_id += 1;
                // Replace the sole untouched empty "new 1" scratchpad when opening the first file.
                if self.documents.len() == 1
                    && self.documents[0].path.is_none()
                    && self.documents[0].content.is_empty()
                    && !self.documents[0].is_dirty
                {
                    self.documents[0] = doc;
                    self.active_tab = 0;
                } else {
                    self.documents.push(doc);
                    self.active_tab = self.documents.len() - 1;
                }
                self.refresh_search();
                self.save_session_now();
            }
            Err(err) => {
                self.set_notice(format!("Failed to open {}: {err}", path.display()));
            }
        }
    }

    pub fn save_tab(&mut self, idx: usize) -> bool {
        if idx >= self.documents.len() {
            return false;
        }
        let existing_path = self.documents[idx].path.clone();
        if let Some(path) = existing_path {
            match self.documents[idx].save_to_path(&path) {
                Ok(()) => {
                    let title = self.documents[idx].title.clone();
                    self.set_notice(format!("Saved {title}"));
                    self.save_session_now();
                    true
                }
                Err(err) => {
                    self.set_notice(format!("Save failed: {err}"));
                    false
                }
            }
        } else {
            self.save_tab_as(idx)
        }
    }

    pub fn save_tab_as(&mut self, idx: usize) -> bool {
        if idx >= self.documents.len() {
            return false;
        }
        let suggested = self.documents[idx].title.clone();
        if let Some(path) = rfd::FileDialog::new().set_file_name(&suggested).save_file() {
            let first_line = self.documents[idx]
                .content
                .lines()
                .next()
                .unwrap_or("")
                .to_owned();
            let detected_lang = self.highlighter.detect_language(Some(&path), &first_line);
            match self.documents[idx].save_to_path(&path) {
                Ok(()) => {
                    if self.documents[idx].language == "Plain Text"
                        && detected_lang != "Plain Text"
                    {
                        self.documents[idx].language = detected_lang;
                    }
                    let title = self.documents[idx].title.clone();
                    self.set_notice(format!("Saved as {title}"));
                    self.save_session_now();
                    true
                }
                Err(err) => {
                    self.set_notice(format!("Save As failed: {err}"));
                    false
                }
            }
        } else {
            false
        }
    }

    pub fn save_all(&mut self) {
        let mut saved = 0usize;
        for idx in 0..self.documents.len() {
            if (self.documents[idx].is_dirty || self.documents[idx].path.is_none())
                && self.save_tab(idx)
            {
                saved += 1;
            }
        }
        if saved > 0 {
            self.set_notice(format!("Saved {saved} file(s)"));
        }
    }

    pub fn request_close_tab(&mut self, idx: usize) {
        if idx >= self.documents.len() {
            return;
        }
        let doc = &self.documents[idx];
        // Ask confirmation before discarding unsaved edits when explicitly closing a tab.
        if doc.is_dirty || (doc.path.is_none() && !doc.content.is_empty()) {
            self.close_confirm_tab = Some(idx);
        } else {
            self.force_close_tab(idx);
        }
    }

    fn force_close_tab(&mut self, idx: usize) {
        if idx >= self.documents.len() {
            return;
        }
        self.documents.remove(idx);
        if self.documents.is_empty() {
            let fresh = Document::new_untitled(self.next_tab_id, self.next_untitled_number);
            self.next_tab_id += 1;
            self.next_untitled_number += 1;
            self.documents.push(fresh);
            self.active_tab = 0;
        } else if self.active_tab >= self.documents.len() {
            self.active_tab = self.documents.len() - 1;
        } else if idx < self.active_tab {
            self.active_tab = self.active_tab.saturating_sub(1);
        }
        self.refresh_search();
        self.save_session_now();
    }

    fn close_other_tabs(&mut self, keep_idx: usize) {
        if keep_idx >= self.documents.len() {
            return;
        }
        let kept = self.documents[keep_idx].clone();
        self.documents.clear();
        self.documents.push(kept);
        self.active_tab = 0;
        self.refresh_search();
        self.save_session_now();
    }

    fn close_all_tabs(&mut self) {
        self.documents.clear();
        let fresh = Document::new_untitled(self.next_tab_id, self.next_untitled_number);
        self.next_tab_id += 1;
        self.next_untitled_number += 1;
        self.documents.push(fresh);
        self.active_tab = 0;
        self.refresh_search();
        self.save_session_now();
    }

    fn open_find_panel(&mut self, with_replace: bool) {
        // Pre-populate query with currently selected single-line text if any.
        let selected = self.selected_text_in_active_doc();
        if let Some(sel) = selected {
            if !sel.is_empty() && !sel.contains('\n') && sel.len() <= 200 {
                self.find_state.options.query = sel;
            }
        }
        self.find_state.open = true;
        self.find_state.show_replace = with_replace;
        self.find_state.request_focus_query = true;
        self.refresh_search();
    }

    fn selected_text_in_active_doc(&self) -> Option<String> {
        let doc = self.active_doc();
        let (start, end) = doc.selection_char_range?;
        if end <= start {
            return None;
        }
        let b_start = char_to_byte_index(&doc.content, start);
        let b_end = char_to_byte_index(&doc.content, end);
        Some(doc.content[b_start..b_end].to_owned())
    }

    fn refresh_search(&mut self) {
        if !self.find_state.open && self.find_state.options.query.is_empty() {
            self.find_state.result.matches.clear();
            self.find_state.result.error = None;
            self.find_state.active_match = None;
            return;
        }
        let text = &self.documents[self.active_tab].content;
        self.find_state.result = find_all(text, &self.find_state.options);
        if self.find_state.result.matches.is_empty() {
            self.find_state.active_match = None;
        } else if let Some(idx) = self.find_state.active_match {
            if idx >= self.find_state.result.matches.len() {
                self.find_state.active_match = Some(0);
            }
        }
        self.find_state.dirty = false;
    }

    fn find_step(&mut self, forward: bool) {
        if self.find_state.options.query.is_empty() {
            self.open_find_panel(false);
            return;
        }
        self.refresh_search();
        if self.find_state.result.matches.is_empty() {
            return;
        }

        let doc = self.active_doc();
        let search_from = if forward {
            doc.selection_char_range
                .map(|(_, end)| end)
                .unwrap_or(doc.cursor_char_index)
        } else {
            doc.selection_char_range
                .map(|(start, _)| start)
                .unwrap_or(doc.cursor_char_index)
        };

        let target = next_match_index(
            &self.find_state.result.matches,
            search_from,
            forward,
            self.find_state.options.wrap_around,
        );
        if let Some(idx) = target {
            let m = self.find_state.result.matches[idx];
            self.find_state.active_match = Some(idx);
            self.pending_cursor_select = Some((m.char_start, m.char_end));
        }
    }

    fn replace_current_match(&mut self) {
        self.refresh_search();
        if self.find_state.result.matches.is_empty() {
            return;
        }

        let idx = match self.find_state.active_match {
            Some(i) if i < self.find_state.result.matches.len() => i,
            _ => {
                let cursor = self.active_doc().cursor_char_index;
                match next_match_index(
                    &self.find_state.result.matches,
                    cursor,
                    true,
                    self.find_state.options.wrap_around,
                ) {
                    Some(i) => i,
                    None => return,
                }
            }
        };

        let m = self.find_state.result.matches[idx];
        let opts = self.find_state.options.clone();
        match replace_match(&self.documents[self.active_tab].content, &m, &opts) {
            Ok((updated, caret)) => {
                let doc = self.active_doc_mut();
                doc.content = updated;
                doc.is_dirty = true;
                doc.cursor_char_index = caret;
                self.pending_cursor_select = Some((caret, caret));
                self.mark_session_dirty();
                self.refresh_search();
                // Automatically highlight the next occurrence just like Notepad++.
                self.find_step(true);
            }
            Err(err) => self.set_notice(format!("Replace error: {err}")),
        }
    }

    fn replace_all_matches(&mut self) {
        let opts = self.find_state.options.clone();
        match replace_all(&self.documents[self.active_tab].content, &opts) {
            Ok((updated, count)) => {
                if count > 0 {
                    let doc = self.active_doc_mut();
                    doc.content = updated;
                    doc.is_dirty = true;
                    self.mark_session_dirty();
                    self.refresh_search();
                }
                self.set_notice(format!("Replaced {count} occurrence(s)"));
            }
            Err(err) => self.set_notice(format!("Replace All error: {err}")),
        }
    }

    fn trim_trailing_whitespace(&mut self) {
        let doc = self.active_doc_mut();
        let trimmed: String = doc
            .content
            .split('\n')
            .map(|line| line.trim_end_matches([' ', '\t']))
            .collect::<Vec<_>>()
            .join("\n");
        if trimmed != doc.content {
            doc.content = trimmed;
            doc.is_dirty = true;
            self.mark_session_dirty();
            self.refresh_search();
            self.set_notice("Trimmed trailing whitespace");
        }
    }

    fn duplicate_current_line(&mut self) {
        let doc = self.active_doc_mut();
        let byte_pos = char_to_byte_index(&doc.content, doc.cursor_char_index);
        let line_start = doc.content[..byte_pos]
            .rfind('\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        let line_end = doc.content[byte_pos..]
            .find('\n')
            .map(|i| byte_pos + i)
            .unwrap_or(doc.content.len());
        let line_text = doc.content[line_start..line_end].to_owned();
        let insert_str = format!("\n{line_text}");
        doc.content.insert_str(line_end, &insert_str);
        doc.is_dirty = true;
        let new_caret = doc.cursor_char_index + line_text.chars().count() + 1;
        self.pending_cursor_select = Some((new_caret, new_caret));
        self.mark_session_dirty();
        self.refresh_search();
    }

    fn set_line_ending(&mut self, le: LineEnding) {
        let doc = self.active_doc_mut();
        if doc.line_ending != le {
            doc.line_ending = le;
            doc.is_dirty = true;
            self.set_notice(format!("Converted line endings to {}", le.label()));
            self.mark_session_dirty();
        }
    }

    fn set_encoding(&mut self, enc: TextEncoding) {
        let doc = self.active_doc_mut();
        if doc.encoding != enc {
            doc.encoding = enc;
            doc.is_dirty = true;
            self.set_notice(format!("Encoding set to {}", enc.label()));
            self.mark_session_dirty();
        }
    }

    fn set_language(&mut self, lang: String) {
        self.active_doc_mut().language = lang.clone();
        self.set_notice(format!("Language: {lang}"));
        self.mark_session_dirty();
    }

    fn adjust_zoom(&mut self, delta: f32) {
        self.settings.font_size =
            (self.settings.font_size + delta).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        self.mark_session_dirty();
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let mut actions: Vec<MenuAction> = Vec::new();
        let mut cycle_next_tab = false;
        let mut cycle_prev_tab = false;
        let mut escape_pressed = false;

        ctx.input_mut(|i| {
            let cmd = Modifiers::COMMAND;
            let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;

            if i.consume_key(cmd, Key::N) {
                actions.push(MenuAction::NewTab);
            }
            if i.consume_key(cmd, Key::O) {
                actions.push(MenuAction::OpenFiles);
            }
            if i.consume_key(cmd_shift, Key::S) {
                actions.push(MenuAction::SaveAs);
            } else if i.consume_key(cmd, Key::S) {
                actions.push(MenuAction::Save);
            }
            if i.consume_key(cmd, Key::W) {
                actions.push(MenuAction::CloseActiveTab);
            }
            if i.consume_key(cmd, Key::F) {
                actions.push(MenuAction::OpenFind);
            }
            if i.consume_key(cmd, Key::H) {
                actions.push(MenuAction::OpenReplace);
            }
            if i.consume_key(cmd, Key::G) {
                actions.push(MenuAction::OpenGotoLine);
            }
            if i.consume_key(cmd, Key::D) {
                actions.push(MenuAction::DuplicateCurrentLine);
            }
            if i.consume_key(Modifiers::SHIFT, Key::F3) {
                actions.push(MenuAction::FindPrev);
            } else if i.consume_key(Modifiers::NONE, Key::F3) {
                actions.push(MenuAction::FindNext);
            }
            if i.consume_key(Modifiers::ALT, Key::Z) {
                actions.push(MenuAction::ToggleWordWrap);
            }
            if i.consume_key(cmd, Key::Plus) || i.consume_key(cmd, Key::Equals) {
                actions.push(MenuAction::ZoomIn);
            }
            if i.consume_key(cmd, Key::Minus) {
                actions.push(MenuAction::ZoomOut);
            }
            if i.consume_key(cmd, Key::Num0) {
                actions.push(MenuAction::ResetZoom);
            }
            if i.consume_key(cmd_shift, Key::Tab) {
                cycle_prev_tab = true;
            } else if i.consume_key(cmd, Key::Tab) {
                cycle_next_tab = true;
            }
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                escape_pressed = true;
            }
        });

        for act in actions {
            self.execute_menu_action(act, ctx);
        }

        if cycle_next_tab && self.documents.len() > 1 {
            self.active_tab = (self.active_tab + 1) % self.documents.len();
            self.refresh_search();
        } else if cycle_prev_tab && self.documents.len() > 1 {
            self.active_tab = (self.active_tab + self.documents.len() - 1) % self.documents.len();
            self.refresh_search();
        }

        if escape_pressed {
            if self.goto_line_open {
                self.goto_line_open = false;
            } else if self.close_confirm_tab.is_some() {
                self.close_confirm_tab = None;
            } else if self.find_state.open {
                self.find_state.open = false;
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        for path in dropped {
            self.open_path(path);
        }
    }

    fn execute_menu_action(&mut self, action: MenuAction, ctx: &egui::Context) {
        match action {
            MenuAction::NewTab => self.new_tab(),
            MenuAction::OpenFiles => self.open_files_dialog(),
            MenuAction::Save => {
                self.save_tab(self.active_tab);
            }
            MenuAction::SaveAs => {
                self.save_tab_as(self.active_tab);
            }
            MenuAction::SaveAll => self.save_all(),
            MenuAction::CloseActiveTab => self.request_close_tab(self.active_tab),
            MenuAction::CloseAllTabs => self.close_all_tabs(),
            MenuAction::Exit => {
                self.save_session_now();
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            MenuAction::TrimTrailingWhitespace => self.trim_trailing_whitespace(),
            MenuAction::DuplicateCurrentLine => self.duplicate_current_line(),
            MenuAction::OpenFind => self.open_find_panel(false),
            MenuAction::OpenReplace => self.open_find_panel(true),
            MenuAction::FindNext => self.find_step(true),
            MenuAction::FindPrev => self.find_step(false),
            MenuAction::OpenGotoLine => {
                self.goto_line_open = true;
                self.goto_line_input.clear();
                self.focus_goto_input = true;
            }
            MenuAction::ToggleWordWrap => {
                self.settings.word_wrap = !self.settings.word_wrap;
                self.mark_session_dirty();
            }
            MenuAction::ToggleLineNumbers => {
                self.settings.show_line_numbers = !self.settings.show_line_numbers;
                self.mark_session_dirty();
            }
            MenuAction::ToggleDarkMode => {
                self.settings.dark_mode = !self.settings.dark_mode;
                self.mark_session_dirty();
            }
            MenuAction::ZoomIn => self.adjust_zoom(1.0),
            MenuAction::ZoomOut => self.adjust_zoom(-1.0),
            MenuAction::ResetZoom => {
                self.settings.font_size = DEFAULT_FONT_SIZE;
                self.mark_session_dirty();
            }
            MenuAction::SetLineEnding(le) => self.set_line_ending(le),
            MenuAction::SetEncoding(enc) => self.set_encoding(enc),
            MenuAction::SetLanguage(lang) => self.set_language(lang),
        }
    }

    fn show_goto_line_modal(&mut self, ctx: &egui::Context) {
        if !self.goto_line_open {
            return;
        }

        let max_line = self.active_doc().stats().line_count;
        let mut open = true;
        let mut jump_target = None;

        egui::Window::new("Go to Line")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 90.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("Line number (1..{max_line}):"));
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.goto_line_input).desired_width(100.0),
                    );
                    if self.focus_goto_input {
                        resp.request_focus();
                        self.focus_goto_input = false;
                    }
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if enter || ui.button("Go").clicked() {
                        if let Ok(line) = self.goto_line_input.trim().parse::<usize>() {
                            jump_target = Some(line.clamp(1, max_line));
                        }
                    }
                });
            });

        if !open {
            self.goto_line_open = false;
        }
        if let Some(target_line) = jump_target {
            let char_idx = line_to_char_index(&self.active_doc().content, target_line);
            self.pending_cursor_select = Some((char_idx, char_idx));
            self.goto_line_open = false;
        }
    }

    fn show_close_confirm_modal(&mut self, ctx: &egui::Context) {
        let Some(tab_idx) = self.close_confirm_tab else {
            return;
        };
        if tab_idx >= self.documents.len() {
            self.close_confirm_tab = None;
            return;
        }

        let title = self.documents[tab_idx].title.clone();
        let mut decision: Option<u8> = None;

        egui::Window::new("Unsaved Changes")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(format!("Save changes to \"{title}\" before closing?"));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        decision = Some(1);
                    }
                    if ui.button("Don't Save").clicked() {
                        decision = Some(2);
                    }
                    if ui.button("Cancel").clicked() {
                        decision = Some(0);
                    }
                });
            });

        match decision {
            Some(1) => {
                self.close_confirm_tab = None;
                if self.save_tab(tab_idx) {
                    self.force_close_tab(tab_idx);
                }
            }
            Some(2) => {
                self.close_confirm_tab = None;
                self.force_close_tab(tab_idx);
            }
            Some(0) => {
                self.close_confirm_tab = None;
            }
            _ => {}
        }
    }

    fn sync_theme_and_title(&mut self, ctx: &egui::Context) {
        if self.applied_dark_mode != Some(self.settings.dark_mode) {
            ctx.set_theme(if self.settings.dark_mode {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            });
            self.applied_dark_mode = Some(self.settings.dark_mode);
        }

        let doc = self.active_doc();
        let prefix = if doc.is_dirty { "*" } else { "" };
        let title = format!("{prefix}{} - Rustpad", doc.title);
        if title != self.last_window_title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.last_window_title = title;
        }
    }
}

impl eframe::App for RustpadApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        self.sync_theme_and_title(&ctx);
        self.handle_shortcuts(&ctx);
        self.handle_dropped_files(&ctx);
        self.maybe_autosave_session();

        // 1. Top Menu Bar
        let menu_action = egui::Panel::top("rustpad_menu_bar")
            .show(ui, |ui| show_menu_bar(self, ui))
            .inner;
        if let Some(action) = menu_action {
            self.execute_menu_action(action, &ctx);
        }

        // 2. Multi-tab Bar
        let tab_action = egui::Panel::top("rustpad_tab_bar")
            .show(ui, |ui| {
                show_tab_bar(&self.documents, self.active_tab, self.settings.dark_mode, ui)
            })
            .inner;
        if let Some(action) = tab_action {
            match action {
                TabAction::Select(idx) => {
                    if idx < self.documents.len() {
                        self.active_tab = idx;
                        self.refresh_search();
                        self.mark_session_dirty();
                    }
                }
                TabAction::Close(idx) => self.request_close_tab(idx),
                TabAction::CloseOthers(idx) => self.close_other_tabs(idx),
                TabAction::CloseAll => self.close_all_tabs(),
                TabAction::NewTab => self.new_tab(),
                TabAction::CopyPath(p) => {
                    ctx.copy_text(p);
                    self.set_notice("Copied full path to clipboard");
                }
            }
        }

        // 3. Dockable Find / Replace Panel
        if self.find_state.open {
            let find_action = egui::Panel::top("rustpad_find_bar")
                .show(ui, |ui| show_find_bar(&mut self.find_state, ui))
                .inner;
            if let Some(action) = find_action {
                match action {
                    FindAction::QueryChanged => {
                        self.find_state.active_match = None;
                        self.refresh_search();
                    }
                    FindAction::FindNext => self.find_step(true),
                    FindAction::FindPrev => self.find_step(false),
                    FindAction::ReplaceCurrent => self.replace_current_match(),
                    FindAction::ReplaceAll => self.replace_all_matches(),
                    FindAction::Close => {
                        self.find_state.open = false;
                    }
                }
            }
        }

        // 4. Bottom Status Bar (declare before CentralPanel so it reserves bottom space)
        let notice = self.current_notice().map(str::to_owned);
        let languages: Vec<String> = self.highlighter.languages().to_vec();
        let status_action = egui::Panel::bottom("rustpad_status_bar")
            .show(ui, |ui| {
                show_status_bar(
                    self.active_doc(),
                    &languages,
                    self.settings.font_size,
                    notice.as_deref(),
                    ui,
                )
            })
            .inner;
        if let Some(action) = status_action {
            match action {
                StatusAction::SetLineEnding(le) => self.set_line_ending(le),
                StatusAction::SetEncoding(enc) => self.set_encoding(enc),
                StatusAction::SetLanguage(lang) => self.set_language(lang),
                StatusAction::ResetZoom => {
                    self.settings.font_size = DEFAULT_FONT_SIZE;
                    self.mark_session_dirty();
                }
            }
        }

        // 5. Central Code Editor + Line Number Gutter
        let dark_mode = self.settings.dark_mode;
        let word_wrap = self.settings.word_wrap;
        let show_line_numbers = self.settings.show_line_numbers;
        let font_size = self.settings.font_size;
        let matches: Vec<_> = if self.find_state.open {
            self.find_state.result.matches.clone()
        } else {
            Vec::new()
        };
        let active_match = if self.find_state.open {
            self.find_state.active_match
        } else {
            None
        };

        let editor_res = egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(ui.style()).inner_margin(0.0))
            .show(ui, |ui| {
                let doc = &mut self.documents[self.active_tab];
                show_editor(
                    doc,
                    &mut self.highlighter,
                    dark_mode,
                    word_wrap,
                    show_line_numbers,
                    font_size,
                    &matches,
                    active_match,
                    &mut self.pending_cursor_select,
                    ui,
                )
            })
            .inner;

        if editor_res.text_changed {
            self.documents[self.active_tab].is_dirty = true;
            self.mark_session_dirty();
            if self.find_state.open {
                self.refresh_search();
            }
        }

        // 6. Dialog Modals
        self.show_goto_line_modal(&ctx);
        self.show_close_confirm_modal(&ctx);

        // Request a gentle wake-up if a debounced session save is pending.
        if self.session_dirty {
            ctx.request_repaint_after(SESSION_DEBOUNCE);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Notepad++-style guarantee: never lose open scratchpads or unsaved edits on exit.
        self.save_session_now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn app_restores_unsaved_scratchpads_and_deduplicates_open_files() {
        let dir = tempdir().unwrap();
        let store = SessionStore::with_root(dir.path().join("session"));
        let sample_file = dir.path().join("demo.rs");
        fs::write(&sample_file, "fn main() {\n    let x = 1;  \n}\n").unwrap();

        {
            let mut app = RustpadApp::new(vec![], store.clone());
            // Opening a file replaces the initial untouched empty "new 1" tab.
            app.open_path(sample_file.clone());
            assert_eq!(app.documents.len(), 1);
            assert_eq!(app.active_doc().language, "Rust");

            // Opening the same file again focuses it without duplicating.
            app.open_path(sample_file.clone());
            assert_eq!(app.documents.len(), 1);

            // Trim trailing whitespace on demo.rs
            app.trim_trailing_whitespace();
            assert_eq!(app.active_doc().content, "fn main() {\n    let x = 1;\n}\n");
            assert!(app.active_doc().is_dirty);

            // Open a scratchpad note tab and type into it without saving to a file.
            app.new_tab();
            app.active_doc_mut().content = "TODO:\n- Test regex find/replace\n".to_owned();
            app.active_doc_mut().is_dirty = true;
            app.find_state.options.query = "TODO".to_owned();
            app.find_state.options.replace_with = "DONE".to_owned();
            app.replace_all_matches();
            assert_eq!(
                app.active_doc().content,
                "DONE:\n- Test regex find/replace\n"
            );

            // Simulate app exit saving session automatically.
            app.save_session_now();
        }

        // Reopen app: both dirty file edits and unsaved scratchpad must be intact!
        let restored = RustpadApp::new(vec![], store);
        assert_eq!(restored.documents.len(), 2);
        assert_eq!(restored.active_tab, 1);
        assert_eq!(
            restored.documents[0].content,
            "fn main() {\n    let x = 1;\n}\n"
        );
        assert!(restored.documents[0].is_dirty);
        assert_eq!(
            restored.documents[1].content,
            "DONE:\n- Test regex find/replace\n"
        );
    }

    #[test]
    fn duplicate_current_line_inserts_copy_below() {
        let dir = tempdir().unwrap();
        let store = SessionStore::with_root(dir.path().join("session"));
        let mut app = RustpadApp::new(vec![], store);
        app.active_doc_mut().content = "first\nsecond\nthird".to_owned();
        app.active_doc_mut().cursor_char_index = 8; // inside "second"
        app.duplicate_current_line();
        assert_eq!(app.active_doc().content, "first\nsecond\nsecond\nthird");
    }
}
