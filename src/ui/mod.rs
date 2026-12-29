pub mod command_palette;
pub mod diagnostics;
pub mod diff_view;
pub mod editor;
pub mod find_bar;
pub mod help_modal;
pub mod large_file_view;
pub mod markdown_preview;
pub mod menu_bar;
pub mod plugin_manager;
pub mod preferences;
pub mod quick_switcher;
pub mod search_results;
pub mod sidebar;
pub mod status_bar;
pub mod tab_bar;
pub mod theme;

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use egui::{Key, Modifiers, RichText, ViewportCommand};

use crate::document::{
    char_to_byte_index, line_comment_prefix, line_to_char_index, move_lines_down, move_lines_up,
    toggle_line_comment, DiskFingerprint, Document, LineEnding, TextEncoding,
};
use crate::ipc::SingleInstanceServer;
use crate::plugins::manager::PluginManager;
use crate::plugins::registry::{
    fetch_and_verify_registry_plugin, fetch_verified_registry_index, now_unix_secs,
    RegistryPluginEntry, SignedRegistryIndex, VerifiedRegistryBundle,
};
use crate::plugins::runtime::{
    execute_wasm_command, DocumentMetadata, OutputTarget, PluginInput, PluginOutput,
};
use crate::search::{
    find_all, next_match_index, replace_all, replace_in_files, replace_in_files_with_progress,
    replace_match, search_in_files, search_in_files_with_progress, search_open_tabs,
    BulkReplaceReport, FileSearchHit, FindInFilesOptions, MultiSearchReport, SearchProgress,
    SearchTarget,
};
use crate::session::{
    AppSettings, AppTheme, SessionStore, DEFAULT_UI_SCALE, MAX_UI_SCALE, MIN_UI_SCALE,
};
use crate::syntax::SyntaxHighlighter;

use command_palette::{show_command_palette, CommandPaletteState};
use diagnostics::{show_diagnostics_panel, DiagnosticsAction, DiagnosticsPanelState};
use diff_view::{show_diff_view, DiffViewState};
use editor::{editor_widget_id, show_editor};
use find_bar::{show_find_bar, FindAction, FindPanelState};
use help_modal::{show_help_modal, HelpModalState, HelpTab};
use large_file_view::{should_use_large_file_view, show_large_file_view};
use markdown_preview::{
    show_markdown_preview, toggle_markdown_task_checkbox, MarkdownPreviewAction,
};
use menu_bar::{show_menu_bar, MenuAction};
use plugin_manager::{
    show_plugin_manager, PluginManagerAction, PluginManagerTab, PluginManagerUiState,
};
use preferences::show_preferences_modal;
use quick_switcher::{show_quick_switcher, QuickSwitchAction, QuickSwitcherState};
use search_results::{
    show_search_results_panel, MultiSearchScope, SearchResultsAction, SearchResultsState,
};
use sidebar::{show_sidebar, SidebarAction, SidebarState};
use status_bar::{show_status_bar, StatusAction};
use tab_bar::{show_tab_bar, TabAction, TabDragState};
use theme::{build_egui_visuals, ThemePalette};

const MIN_FONT_SIZE: f32 = 9.0;
const MAX_FONT_SIZE: f32 = 36.0;
const DEFAULT_FONT_SIZE: f32 = 14.0;
const SESSION_DEBOUNCE: Duration = Duration::from_millis(1200);
const NOTICE_DURATION: Duration = Duration::from_secs(4);
const DISK_POLL_INTERVAL: Duration = Duration::from_secs(2);
const MAX_CLOSED_TABS: usize = 20;
const MAX_CLOSED_TABS_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone)]
struct ClosedTabSnapshot {
    title: String,
    path: Option<PathBuf>,
    content: String,
    is_dirty: bool,
    line_ending: LineEnding,
    encoding: TextEncoding,
    language: String,
    cursor_char_index: usize,
    bookmarks: BTreeSet<usize>,
}

/// Results delivered from non-blocking worker threads (WASM plugins, registry fetches, file search/replace).
enum BgTaskResult {
    PluginFinished {
        doc_id: u64,
        expected_revision: u64,
        selection_range: Option<(usize, usize)>,
        plugin_name: String,
        result: Result<PluginOutput, String>,
    },
    RegistriesRefreshed(Vec<(String, Result<SignedRegistryIndex, String>)>),
    RegistryPluginDownloaded(Result<VerifiedRegistryBundle, String>),
    MultiSearchFinished(MultiSearchReport),
    ReplacePreviewFinished(BulkReplaceReport),
    ReplaceFilesFinished(BulkReplaceReport),
}

/// Which editor pane currently owns focus when Split View is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorPane {
    Left,
    Right,
}

pub struct NotepadRsApp {
    pub documents: Vec<Document>,
    pub active_tab: usize,
    pub split_tab: Option<usize>,
    pub active_pane: EditorPane,
    pub next_tab_id: u64,
    pub next_untitled_number: usize,
    pub settings: AppSettings,
    pub session_store: SessionStore,
    pub highlighter: SyntaxHighlighter,
    pub find_state: FindPanelState,
    pub search_results: SearchResultsState,
    pub sidebar: SidebarState,
    pub quick_switcher: QuickSwitcherState,
    pub command_palette: CommandPaletteState,
    pub diagnostics: DiagnosticsPanelState,
    pub diff_view: DiffViewState,
    pub tab_drag: TabDragState,
    pub plugin_manager: PluginManager,
    pub plugin_manager_ui: PluginManagerUiState,
    pub help_modal: HelpModalState,

    bg_tx: mpsc::Sender<BgTaskResult>,
    bg_rx: mpsc::Receiver<BgTaskResult>,
    ipc_server: Option<SingleInstanceServer>,
    closed_tabs: VecDeque<ClosedTabSnapshot>,
    closed_tabs_bytes: usize,
    active_search_progress: Option<Arc<SearchProgress>>,
    active_search_label: Option<String>,
    plugin_running: bool,
    last_disk_check: Instant,
    session_dirty: bool,
    last_change_at: Option<Instant>,
    pending_left_cursor: Option<(usize, usize)>,
    pending_right_cursor: Option<(usize, usize)>,
    goto_line_open: bool,
    goto_line_input: String,
    focus_goto_input: bool,
    preferences_open: bool,
    close_confirm_tab: Option<usize>,
    status_notice: Option<(String, Instant)>,
    last_window_title: String,
    applied_theme: Option<AppTheme>,
    applied_ui_scale_bits: Option<u32>,
}

impl NotepadRsApp {
    /// Initializes the app, restoring any previous Notepad++-style session and opening CLI files.
    pub fn new(initial_files: Vec<PathBuf>, session_store: SessionStore) -> Self {
        let plugin_root = session_store.root_dir().to_path_buf();
        Self::with_plugin_manager(
            initial_files,
            session_store,
            PluginManager::with_root(plugin_root, false),
        )
    }

    /// Initializes the app with an explicit `PluginManager` (e.g. supporting `--safe-mode`).
    pub fn with_plugin_manager(
        initial_files: Vec<PathBuf>,
        session_store: SessionStore,
        plugin_manager: PluginManager,
    ) -> Self {
        let highlighter = SyntaxHighlighter::new();
        let (bg_tx, bg_rx) = mpsc::channel();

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

        let mut sidebar = SidebarState::default();
        if let Some(root) = settings.workspace_root.clone() {
            if root.is_dir() {
                sidebar.set_root(root);
            }
        }

        let split_tab = if settings.split_view {
            Some(if documents.len() > 1 {
                (active_tab + 1) % documents.len()
            } else {
                active_tab
            })
        } else {
            None
        };

        let mut app = Self {
            documents,
            active_tab,
            split_tab,
            active_pane: EditorPane::Left,
            next_tab_id,
            next_untitled_number,
            settings,
            session_store,
            highlighter,
            find_state: FindPanelState::default(),
            search_results: SearchResultsState::default(),
            sidebar,
            quick_switcher: QuickSwitcherState::default(),
            command_palette: CommandPaletteState::default(),
            diagnostics: DiagnosticsPanelState::default(),
            diff_view: DiffViewState::default(),
            tab_drag: TabDragState::default(),
            plugin_manager,
            plugin_manager_ui: PluginManagerUiState::default(),
            help_modal: HelpModalState::default(),
            bg_tx,
            bg_rx,
            ipc_server: None,
            closed_tabs: VecDeque::new(),
            closed_tabs_bytes: 0,
            active_search_progress: None,
            active_search_label: None,
            plugin_running: false,
            last_disk_check: Instant::now(),
            session_dirty: false,
            last_change_at: None,
            pending_left_cursor: None,
            pending_right_cursor: None,
            goto_line_open: false,
            goto_line_input: String::new(),
            focus_goto_input: false,
            preferences_open: false,
            close_confirm_tab: None,
            status_notice: None,
            last_window_title: String::new(),
            applied_theme: None,
            applied_ui_scale_bits: None,
        };

        for path in initial_files {
            if path.is_dir() {
                app.set_workspace_folder(path);
            } else {
                app.open_path(path);
            }
        }

        app
    }

    /// Attaches the primary-instance IPC server so secondary launches forward paths here.
    pub fn set_ipc_server(&mut self, server: SingleInstanceServer) {
        self.ipc_server = Some(server);
    }

    fn poll_ipc_requests(&mut self, ctx: &egui::Context) {
        let mut incoming: Vec<Vec<PathBuf>> = Vec::new();
        if let Some(ref server) = self.ipc_server {
            while let Ok(paths) = server.rx.try_recv() {
                incoming.push(paths);
            }
        }
        if incoming.is_empty() {
            return;
        }
        for batch in incoming {
            for path in batch {
                if path.is_dir() {
                    self.set_workspace_folder(path);
                } else {
                    self.open_path(path);
                }
            }
        }
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    fn build_plugin_input_for(&self, doc_idx: usize) -> (PluginInput, Option<(usize, usize)>) {
        let doc = &self.documents[doc_idx];
        let selection_range = doc.selection_char_range;
        let selection_text = selection_range.and_then(|(start, end)| {
            if end <= start {
                return None;
            }
            let b_start = doc.char_to_byte(start);
            let b_end = doc.char_to_byte(end);
            Some(doc.content[b_start..b_end].to_owned())
        });
        let (line, col) = doc.char_to_line_col(doc.cursor_char_index);
        let input = PluginInput {
            document_text: doc.content.clone(),
            selection_text,
            metadata: DocumentMetadata {
                filename: doc.title.clone(),
                language: doc.language.clone(),
                cursor_line: line as u32,
                cursor_col: col as u32,
            },
        };
        (input, selection_range)
    }

    fn apply_plugin_output(
        &mut self,
        doc_id: u64,
        expected_revision: Option<u64>,
        selection_range: Option<(usize, usize)>,
        plugin_name: &str,
        result: Result<PluginOutput, String>,
    ) {
        match result {
            Ok(out) => {
                if !out.diagnostics.is_empty() {
                    self.diagnostics.source_plugin = plugin_name.to_owned();
                    self.diagnostics.items = out.diagnostics;
                    self.diagnostics.open = true;
                }

                if let Some((target, new_text)) = out.replacement {
                    if let Some(doc_idx) = self.documents.iter().position(|d| d.id == doc_id) {
                        if let Some(exp_rev) = expected_revision {
                            if self.documents[doc_idx].revision != exp_rev {
                                self.set_notice(format!(
                                    "Discarded `{plugin_name}` edit because the buffer changed while running"
                                ));
                                return;
                            }
                        }

                        let mut new_selection: Option<(usize, usize)> = None;
                        let updated = match target {
                            OutputTarget::ReplaceSelection => {
                                if let Some((start_char, end_char)) = selection_range {
                                    let lo_char = start_char.min(end_char);
                                    let hi_char = start_char.max(end_char);
                                    let b_start = self.documents[doc_idx].char_to_byte(lo_char);
                                    let b_end = self.documents[doc_idx].char_to_byte(hi_char);
                                    let mut text = self.documents[doc_idx].content.clone();
                                    let lo = b_start.min(b_end).min(text.len());
                                    let hi = b_start.max(b_end).min(text.len());
                                    text.replace_range(lo..hi, &new_text);
                                    let new_end = lo_char + new_text.chars().count();
                                    new_selection = Some((lo_char, new_end));
                                    text
                                } else {
                                    new_text
                                }
                            }
                            OutputTarget::ReplaceDocument => new_text,
                        };
                        self.documents[doc_idx].apply_edit(updated, new_selection.map(|(_, e)| e));
                        if let Some(sel) = new_selection {
                            if self.settings.split_view
                                && self.split_tab == Some(doc_idx)
                                && self.active_pane == EditorPane::Right
                            {
                                self.pending_right_cursor = Some(sel);
                            } else if self.active_tab == doc_idx {
                                self.pending_left_cursor = Some(sel);
                            } else if self.settings.split_view && self.split_tab == Some(doc_idx) {
                                self.pending_right_cursor = Some(sel);
                            }
                        }
                        self.mark_session_dirty();
                        if self.find_state.open {
                            self.refresh_search();
                        }
                    }
                }

                if let Some(msg) = out.notice {
                    self.set_notice(msg);
                } else {
                    self.set_notice(format!("Plugin `{plugin_name}` finished"));
                }
            }
            Err(err) => {
                self.set_notice(format!("Plugin error: {err}"));
            }
        }
    }

    /// Synchronously executes a verified WASM plugin command (used in tests and direct calls).
    pub fn run_plugin_command(&mut self, plugin_id: &str, command_id: &str) {
        let focused = self.focused_doc_idx();
        let doc_id = self.documents[focused].id;
        let (input, selection_range) = self.build_plugin_input_for(focused);
        let res = self
            .plugin_manager
            .run_command(plugin_id, command_id, &input);
        self.apply_plugin_output(doc_id, None, selection_range, plugin_id, res);
    }

    /// Runs a verified WASM plugin command on a background worker thread so the UI never stutters.
    pub fn run_plugin_command_async(
        &mut self,
        plugin_id: &str,
        command_id: &str,
        ctx: &egui::Context,
    ) {
        if self.plugin_running {
            self.set_notice("A plugin command is already running...");
            return;
        }
        let prepared = match self.plugin_manager.prepare_command(plugin_id, command_id) {
            Ok(p) => p,
            Err(err) => {
                self.set_notice(format!("Plugin blocked: {err}"));
                return;
            }
        };

        let focused = self.focused_doc_idx();
        let doc_id = self.documents[focused].id;
        let expected_revision = self.documents[focused].revision;
        let (input, selection_range) = self.build_plugin_input_for(focused);

        self.plugin_running = true;
        self.set_notice(format!(
            "Running {}: {}...",
            prepared.plugin_name, prepared.command_title
        ));

        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = execute_wasm_command(
                &prepared.wasm_bytes,
                &prepared.export_name,
                &prepared.approved_caps,
                &prepared.limits,
                &input,
            )
            .map_err(|e| e.to_string());
            let _ = tx.send(BgTaskResult::PluginFinished {
                doc_id,
                expected_revision,
                selection_range,
                plugin_name: prepared.plugin_name,
                result,
            });
            repaint_ctx.request_repaint();
        });
    }

    fn spawn_refresh_registries(&mut self, ctx: &egui::Context) {
        let regs = self.plugin_manager.registry_store.registries.clone();
        if regs.is_empty() {
            return;
        }
        self.plugin_manager_ui.busy_status = Some("Refreshing signed catalogs...".to_owned());
        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let now = now_unix_secs();
            let results: Vec<(String, Result<SignedRegistryIndex, String>)> = regs
                .iter()
                .map(|r| {
                    (
                        r.index_source.clone(),
                        fetch_verified_registry_index(r, now),
                    )
                })
                .collect();
            let _ = tx.send(BgTaskResult::RegistriesRefreshed(results));
            repaint_ctx.request_repaint();
        });
    }

    fn spawn_install_from_registry(
        &mut self,
        registry_source: String,
        entry: RegistryPluginEntry,
        ctx: &egui::Context,
    ) {
        self.plugin_manager_ui.busy_status =
            Some(format!("Downloading & verifying `{}`...", entry.id));
        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = fetch_and_verify_registry_plugin(&registry_source, &entry);
            let _ = tx.send(BgTaskResult::RegistryPluginDownloaded(res));
            repaint_ctx.request_repaint();
        });
    }

    fn poll_background_tasks(&mut self) {
        while let Ok(msg) = self.bg_rx.try_recv() {
            match msg {
                BgTaskResult::PluginFinished {
                    doc_id,
                    expected_revision,
                    selection_range,
                    plugin_name,
                    result,
                } => {
                    self.plugin_running = false;
                    self.apply_plugin_output(
                        doc_id,
                        Some(expected_revision),
                        selection_range,
                        &plugin_name,
                        result,
                    );
                }
                BgTaskResult::RegistriesRefreshed(results) => {
                    self.plugin_manager_ui.busy_status = None;
                    let mut ok_count = 0usize;
                    let mut errors = Vec::new();
                    for (src, res) in results {
                        match res {
                            Ok(index) => {
                                self.plugin_manager.record_verified_registry(src, index);
                                ok_count += 1;
                            }
                            Err(e) => errors.push(e),
                        }
                    }
                    if errors.is_empty() {
                        self.set_notice(format!("Verified {ok_count} signed registry catalog(s)"));
                    } else {
                        self.set_notice(format!(
                            "Refreshed {ok_count} catalog(s); error: {}",
                            errors[0]
                        ));
                    }
                }
                BgTaskResult::RegistryPluginDownloaded(res) => {
                    self.plugin_manager_ui.busy_status = None;
                    match res.and_then(|b| self.plugin_manager.install_verified_bundle(b)) {
                        Ok(id) => {
                            self.plugin_manager_ui.tab = PluginManagerTab::Installed;
                            self.set_notice(format!(
                                "Downloaded & verified `{id}` — review capabilities & click Approve"
                            ));
                        }
                        Err(err) => {
                            self.set_notice(format!("Registry install blocked: {err}"));
                        }
                    }
                }
                BgTaskResult::MultiSearchFinished(report) => {
                    self.active_search_progress = None;
                    self.active_search_label = None;
                    if report.cancelled {
                        self.set_notice(format!(
                            "Search cancelled ({} file(s) scanned, {} hit(s))",
                            report.files_searched,
                            report.hits.len()
                        ));
                    }
                    self.search_results.report = Some(report);
                }
                BgTaskResult::ReplacePreviewFinished(preview) => {
                    self.active_search_progress = None;
                    self.active_search_label = None;
                    if let Some(ref err) = preview.error {
                        self.set_notice(format!("Replace preview error: {err}"));
                    } else if preview.cancelled {
                        self.set_notice("Replace preview cancelled");
                    } else {
                        self.set_notice(format!(
                            "Preview: {} occurrence(s) in {} file(s) — click Confirm to apply",
                            preview.total_replacements, preview.files_modified
                        ));
                    }
                    self.search_results.replace_preview = Some(preview);
                }
                BgTaskResult::ReplaceFilesFinished(report) => {
                    self.active_search_progress = None;
                    self.active_search_label = None;
                    self.apply_replace_files_report(report);
                }
            }
        }
    }

    fn maybe_poll_external_disk_changes(&mut self) {
        if self.last_disk_check.elapsed() < DISK_POLL_INTERVAL {
            return;
        }
        self.last_disk_check = Instant::now();
        let idx = self.focused_doc_idx();
        if !self.documents[idx].externally_modified {
            self.documents[idx].check_external_modification();
        }
    }

    /// Returns the index of the document currently focused (Left or Right split pane).
    pub fn focused_doc_idx(&self) -> usize {
        if self.settings.split_view && self.active_pane == EditorPane::Right {
            if let Some(idx) = self.split_tab {
                if idx < self.documents.len() {
                    return idx;
                }
            }
        }
        self.active_tab.min(self.documents.len().saturating_sub(1))
    }

    pub fn active_doc(&self) -> &Document {
        &self.documents[self.focused_doc_idx()]
    }

    pub fn active_doc_mut(&mut self) -> &mut Document {
        let idx = self.focused_doc_idx();
        &mut self.documents[idx]
    }

    fn set_pending_cursor_for_focused_pane(&mut self, range: (usize, usize)) {
        if self.settings.split_view && self.active_pane == EditorPane::Right {
            self.pending_right_cursor = Some(range);
        } else {
            self.pending_left_cursor = Some(range);
        }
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
        let new_idx = self.documents.len() - 1;
        self.active_tab = new_idx;
        self.active_pane = EditorPane::Left;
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

    pub fn open_folder_dialog(&mut self) {
        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
            self.set_workspace_folder(dir);
        }
    }

    pub fn set_workspace_folder(&mut self, dir: PathBuf) {
        self.sidebar.set_root(dir.clone());
        self.settings.workspace_root = Some(dir.clone());
        self.settings.show_sidebar = true;
        self.search_results.directory_input = dir.display().to_string();
        self.set_notice(format!("Opened folder: {}", dir.display()));
        self.save_session_now();
    }

    pub fn create_note_in_folder(&mut self, path: PathBuf) {
        let Some(root) = self.settings.workspace_root.as_ref() else {
            self.set_notice("Open a workspace folder before creating a note");
            return;
        };
        let valid_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(crate::fs_util::is_safe_single_filename);
        if !valid_name || path.parent() != Some(root.as_path()) {
            self.set_notice("Invalid note filename: must stay inside the open workspace folder");
            return;
        }
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if meta.file_type().is_symlink() {
                self.set_notice("Refusing to create or open symlinked note path");
                return;
            }
        }
        if !path.exists() {
            let heading = path
                .file_stem()
                .map(|s| format!("# {}\n\n", s.to_string_lossy()))
                .unwrap_or_default();
            if let Err(err) = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .and_then(|mut f| std::io::Write::write_all(&mut f, heading.as_bytes()))
            {
                self.set_notice(format!("Could not create note: {err}"));
                return;
            }
        }
        self.sidebar.refresh();
        self.open_path(path);
    }

    pub fn open_path(&mut self, path: PathBuf) {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());

        // If already open, switch to that tab.
        if let Some(existing_idx) = self.documents.iter().position(|d| {
            d.canonical_path
                .as_ref()
                .or(d.path.as_ref())
                .is_some_and(|p| *p == canonical)
        }) {
            self.active_tab = existing_idx;
            self.active_pane = EditorPane::Left;
            self.settings.record_recent_file(path);
            self.refresh_search();
            self.save_session_now();
            return;
        }

        // Read at most 512 bytes for shebang language detection instead of loading the file twice.
        let first_line_hint = read_first_line_hint(&path);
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
                self.settings.record_recent_file(path);
                self.active_pane = EditorPane::Left;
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
                    if self.documents[idx].language == "Plain Text" && detected_lang != "Plain Text"
                    {
                        self.documents[idx].language = detected_lang;
                    }
                    self.settings.record_recent_file(path);
                    let title = self.documents[idx].title.clone();
                    self.set_notice(format!("Saved as {title}"));
                    self.sidebar.refresh();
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

    /// Reorders a tab from index `from` to index `to`, keeping active & split tab indices aligned.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.documents.len() || to >= self.documents.len() || from == to {
            return;
        }

        let doc = self.documents.remove(from);
        self.documents.insert(to, doc);

        self.active_tab = remap_index_after_move(self.active_tab, from, to);
        if let Some(st) = self.split_tab {
            self.split_tab = Some(remap_index_after_move(st, from, to));
        }

        self.mark_session_dirty();
    }

    pub fn toggle_split_view(&mut self) {
        self.settings.split_view = !self.settings.split_view;
        if self.settings.split_view {
            if self.split_tab.is_none() || self.split_tab.unwrap_or(0) >= self.documents.len() {
                self.split_tab = Some(if self.documents.len() > 1 {
                    (self.active_tab + 1) % self.documents.len()
                } else {
                    self.active_tab
                });
            }
        } else {
            self.active_pane = EditorPane::Left;
        }
        self.mark_session_dirty();
    }

    pub fn open_tab_in_split(&mut self, idx: usize) {
        if idx >= self.documents.len() {
            return;
        }
        self.settings.split_view = true;
        self.split_tab = Some(idx);
        self.active_pane = EditorPane::Right;
        self.mark_session_dirty();
    }

    pub fn swap_split_panes(&mut self) {
        if let Some(right_idx) = self.split_tab {
            if right_idx < self.documents.len() {
                let left_idx = self.active_tab;
                self.active_tab = right_idx;
                self.split_tab = Some(left_idx);
                self.mark_session_dirty();
            }
        }
    }

    pub fn toggle_markdown_preview(&mut self) {
        self.settings.markdown_preview = !self.settings.markdown_preview;
        self.mark_session_dirty();
    }

    pub fn toggle_sidebar(&mut self) {
        self.settings.show_sidebar = !self.settings.show_sidebar;
        self.mark_session_dirty();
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

    pub fn has_closed_tabs(&self) -> bool {
        !self.closed_tabs.is_empty()
    }

    fn push_closed_tab(&mut self, doc: Document) {
        // Ignore untouched empty untitled scratchpads.
        if doc.path.is_none() && doc.content.is_empty() && !doc.is_dirty {
            return;
        }
        // Only retain in-memory content if it fits within our memory cap; for huge disk-backed files,
        // store empty content and re-read from disk on reopen.
        let keep_content = doc.path.is_none() || doc.is_dirty;
        let content = if keep_content && doc.content.len() <= MAX_CLOSED_TABS_BYTES {
            doc.content
        } else {
            String::new()
        };
        let bytes = content.len();
        self.closed_tabs_bytes = self.closed_tabs_bytes.saturating_add(bytes);
        self.closed_tabs.push_back(ClosedTabSnapshot {
            title: doc.title,
            path: doc.path,
            content,
            is_dirty: doc.is_dirty,
            line_ending: doc.line_ending,
            encoding: doc.encoding,
            language: doc.language,
            cursor_char_index: doc.cursor_char_index,
            bookmarks: doc.bookmarks,
        });
        while self.closed_tabs.len() > MAX_CLOSED_TABS
            || (self.closed_tabs_bytes > MAX_CLOSED_TABS_BYTES && self.closed_tabs.len() > 1)
        {
            if let Some(evicted) = self.closed_tabs.pop_front() {
                self.closed_tabs_bytes =
                    self.closed_tabs_bytes.saturating_sub(evicted.content.len());
            } else {
                break;
            }
        }
    }

    /// Reopens the most recently closed tab (`Ctrl+Shift+T`), restoring scratchpads and disk tabs.
    pub fn reopen_closed_tab(&mut self) -> bool {
        let Some(snap) = self.closed_tabs.pop_back() else {
            self.set_notice("No recently closed tabs to reopen");
            return false;
        };
        self.closed_tabs_bytes = self.closed_tabs_bytes.saturating_sub(snap.content.len());

        // If clean disk-backed tab, prefer reloading fresh from disk (or focusing if already open).
        if let Some(ref path) = snap.path {
            if !snap.is_dirty && snap.content.is_empty() && path.exists() {
                self.open_path(path.clone());
                let active = self.active_tab;
                self.documents[active].bookmarks = snap.bookmarks;
                self.documents[active].cursor_char_index = snap
                    .cursor_char_index
                    .min(self.documents[active].char_count());
                self.set_notice(format!("Reopened {}", self.documents[active].title));
                return true;
            }
        }

        let disk_fingerprint = snap.path.as_deref().and_then(DiskFingerprint::read);
        let doc = Document::from_restored(
            self.next_tab_id,
            snap.title.clone(),
            snap.path,
            snap.content,
            snap.is_dirty,
            snap.line_ending,
            snap.encoding,
            snap.language,
            snap.cursor_char_index,
            disk_fingerprint,
            snap.bookmarks,
        );
        self.next_tab_id += 1;

        // Replace untouched empty "new 1" scratchpad if it's the only tab.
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
        self.active_pane = EditorPane::Left;
        self.set_notice(format!("Reopened {}", snap.title));
        self.refresh_search();
        self.save_session_now();
        true
    }

    fn force_close_tab(&mut self, idx: usize) {
        if idx >= self.documents.len() {
            return;
        }
        let removed = self.documents.remove(idx);
        self.push_closed_tab(removed);
        if self.documents.is_empty() {
            let fresh = Document::new_untitled(self.next_tab_id, self.next_untitled_number);
            self.next_tab_id += 1;
            self.next_untitled_number += 1;
            self.documents.push(fresh);
            self.active_tab = 0;
            self.split_tab = if self.settings.split_view {
                Some(0)
            } else {
                None
            };
        } else {
            self.active_tab = remap_index_after_remove(self.active_tab, idx, self.documents.len());
            if let Some(st) = self.split_tab {
                self.split_tab = Some(remap_index_after_remove(st, idx, self.documents.len()));
            }
        }
        self.diff_view.invalidate();
        self.refresh_search();
        self.save_session_now();
    }

    fn close_other_tabs(&mut self, keep_idx: usize) {
        if keep_idx >= self.documents.len() {
            return;
        }
        let old_docs = std::mem::take(&mut self.documents);
        let mut kept = None;
        for (i, doc) in old_docs.into_iter().enumerate() {
            if i == keep_idx {
                kept = Some(doc);
            } else {
                self.push_closed_tab(doc);
            }
        }
        if let Some(doc) = kept {
            self.documents.push(doc);
        }
        self.active_tab = 0;
        if self.settings.split_view {
            self.split_tab = Some(0);
        }
        self.diff_view.invalidate();
        self.refresh_search();
        self.save_session_now();
    }

    fn close_all_tabs(&mut self) {
        let old_docs = std::mem::take(&mut self.documents);
        for doc in old_docs {
            self.push_closed_tab(doc);
        }
        let fresh = Document::new_untitled(self.next_tab_id, self.next_untitled_number);
        self.next_tab_id += 1;
        self.next_untitled_number += 1;
        self.documents.push(fresh);
        self.active_tab = 0;
        if self.settings.split_view {
            self.split_tab = Some(0);
        }
        self.diff_view.invalidate();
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

    fn open_multi_search_panel(&mut self, scope: MultiSearchScope) {
        if let Some(sel) = self.selected_text_in_active_doc() {
            if !sel.is_empty() && !sel.contains('\n') && sel.len() <= 200 {
                self.search_results.options.query = sel;
            }
        }
        if self.search_results.directory_input.is_empty() {
            if let Some(root) = &self.settings.workspace_root {
                self.search_results.directory_input = root.display().to_string();
            } else if let Some(parent) = self.active_doc().path.as_ref().and_then(|p| p.parent()) {
                self.search_results.directory_input = parent.display().to_string();
            }
        }
        self.search_results.scope = scope;
        self.search_results.open = true;
        self.search_results.request_focus_query = true;
    }

    pub fn run_multi_search(&mut self) {
        self.search_results.replace_preview = None;
        let report = match self.search_results.scope {
            MultiSearchScope::OpenTabs => {
                search_open_tabs(&self.documents, &self.search_results.options)
            }
            MultiSearchScope::Directory => {
                let dir = PathBuf::from(self.search_results.directory_input.trim());
                let opts = FindInFilesOptions {
                    search: self.search_results.options.clone(),
                    directory: dir,
                    file_filter: self.search_results.file_filter.clone(),
                    ..Default::default()
                };
                search_in_files(&opts)
            }
        };
        self.search_results.report = Some(report);
    }

    pub fn replace_in_open_tabs(&mut self) {
        let opts = self.search_results.options.clone();
        if opts.query.is_empty() {
            return;
        }
        let mut tabs_modified = 0usize;
        let mut total_replacements = 0usize;
        for doc in &mut self.documents {
            match replace_all(&doc.content, &opts) {
                Ok((updated, count)) if count > 0 => {
                    doc.apply_edit(updated, None);
                    tabs_modified += 1;
                    total_replacements += count;
                }
                Ok(_) => {}
                Err(err) => {
                    self.set_notice(format!("Replace in Open Tabs error: {err}"));
                    return;
                }
            }
        }
        if total_replacements > 0 {
            self.mark_session_dirty();
            self.refresh_search();
            self.run_multi_search();
        }
        self.set_notice(format!(
            "Replaced {total_replacements} occurrence(s) across {tabs_modified} open tab(s)"
        ));
    }

    fn build_find_in_files_options(&self) -> FindInFilesOptions {
        FindInFilesOptions {
            search: self.search_results.options.clone(),
            directory: PathBuf::from(self.search_results.directory_input.trim()),
            file_filter: self.search_results.file_filter.clone(),
            ..Default::default()
        }
    }

    /// Runs Open Tabs search synchronously (in-memory) or Directory search on a cancellable background thread.
    pub fn run_multi_search_async(&mut self, ctx: &egui::Context) {
        if self.search_results.scope == MultiSearchScope::OpenTabs {
            self.run_multi_search();
            return;
        }
        if self.active_search_progress.is_some() {
            self.set_notice("A directory search/replace task is already running...");
            return;
        }
        self.search_results.replace_preview = None;
        let opts = self.build_find_in_files_options();
        let progress = Arc::new(SearchProgress::default());
        self.active_search_progress = Some(Arc::clone(&progress));
        self.active_search_label = Some("Searching files".to_owned());

        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let report = search_in_files_with_progress(&opts, &progress);
            let _ = tx.send(BgTaskResult::MultiSearchFinished(report));
            repaint_ctx.request_repaint();
        });
    }

    pub fn preview_replace_in_files(&mut self) {
        let opts = self.build_find_in_files_options();
        let preview = replace_in_files(&opts, true);
        if let Some(ref err) = preview.error {
            self.set_notice(format!("Replace preview error: {err}"));
        } else {
            self.set_notice(format!(
                "Preview: {} occurrence(s) in {} file(s) — click Confirm to apply",
                preview.total_replacements, preview.files_modified
            ));
        }
        self.search_results.replace_preview = Some(preview);
    }

    pub fn preview_replace_in_files_async(&mut self, ctx: &egui::Context) {
        if self.active_search_progress.is_some() {
            self.set_notice("A directory search/replace task is already running...");
            return;
        }
        let opts = self.build_find_in_files_options();
        let progress = Arc::new(SearchProgress::default());
        self.active_search_progress = Some(Arc::clone(&progress));
        self.active_search_label = Some("Previewing replacements".to_owned());

        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let preview = replace_in_files_with_progress(&opts, true, &progress);
            let _ = tx.send(BgTaskResult::ReplacePreviewFinished(preview));
            repaint_ctx.request_repaint();
        });
    }

    pub fn confirm_replace_in_files(&mut self) {
        let opts = self.build_find_in_files_options();
        let report = replace_in_files(&opts, false);
        self.apply_replace_files_report(report);
    }

    pub fn confirm_replace_in_files_async(&mut self, ctx: &egui::Context) {
        if self.active_search_progress.is_some() {
            self.set_notice("A directory search/replace task is already running...");
            return;
        }
        self.search_results.replace_preview = None;
        let opts = self.build_find_in_files_options();
        let progress = Arc::new(SearchProgress::default());
        self.active_search_progress = Some(Arc::clone(&progress));
        self.active_search_label = Some("Replacing in files".to_owned());

        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let report = replace_in_files_with_progress(&opts, false, &progress);
            let _ = tx.send(BgTaskResult::ReplaceFilesFinished(report));
            repaint_ctx.request_repaint();
        });
    }

    pub fn cancel_active_search(&mut self) {
        if let Some(ref progress) = self.active_search_progress {
            progress.cancel();
            self.set_notice("Cancelling background search/replace...");
        }
    }

    fn apply_replace_files_report(&mut self, report: BulkReplaceReport) {
        self.search_results.replace_preview = None;

        if let Some(ref err) = report.error {
            self.set_notice(format!("Replace in Files error: {err}"));
            return;
        }

        // Sync any open clean tabs whose backing files were just modified on disk.
        let modified_canon: HashSet<PathBuf> = report
            .modified_paths
            .iter()
            .map(|p| p.canonicalize().unwrap_or_else(|_| p.clone()))
            .collect();
        for doc in &mut self.documents {
            if let Some(canon) = doc.canonical_path.as_ref().or(doc.path.as_ref()) {
                if modified_canon.contains(canon) {
                    if !doc.is_dirty {
                        let _ = doc.reload_from_disk();
                    } else {
                        doc.externally_modified = true;
                    }
                }
            }
        }

        self.refresh_search();
        let cancel_note = if report.cancelled { " (cancelled)" } else { "" };
        if report.write_errors.is_empty() {
            self.set_notice(format!(
                "Replaced {} occurrence(s) in {} file(s) on disk{cancel_note}",
                report.total_replacements, report.files_modified
            ));
        } else {
            self.set_notice(format!(
                "Replaced {} occurrence(s) in {} file(s); {} write error(s){cancel_note}",
                report.total_replacements,
                report.files_modified,
                report.write_errors.len()
            ));
        }
    }

    fn toggle_bookmark_active(&mut self) {
        let focused = self.focused_doc_idx();
        let (line, _) =
            self.documents[focused].char_to_line_col(self.documents[focused].cursor_char_index);
        let added = self.documents[focused].toggle_bookmark(line);
        self.mark_session_dirty();
        self.set_notice(if added {
            format!("Bookmarked line {line}")
        } else {
            format!("Removed bookmark on line {line}")
        });
    }

    fn jump_bookmark(&mut self, forward: bool) {
        let focused = self.focused_doc_idx();
        let (cur_line, _) =
            self.documents[focused].char_to_line_col(self.documents[focused].cursor_char_index);
        let target = if forward {
            self.documents[focused].next_bookmark(cur_line)
        } else {
            self.documents[focused].prev_bookmark(cur_line)
        };
        if let Some(line) = target {
            let char_idx = self.documents[focused].line_to_char(line);
            self.set_pending_cursor_for_focused_pane((char_idx, char_idx));
        } else {
            self.set_notice("No bookmarks in current tab");
        }
    }

    fn copy_bookmarked_lines(&mut self, ctx: &egui::Context) {
        let focused = self.focused_doc_idx();
        if let Some(text) = self.documents[focused].bookmarked_lines_text() {
            let count = self.documents[focused].bookmarks.len();
            ctx.copy_text(text);
            self.set_notice(format!("Copied {count} bookmarked line(s) to clipboard"));
        } else {
            self.set_notice("No bookmarked lines to copy");
        }
    }

    fn delete_bookmarked_lines(&mut self) {
        let focused = self.focused_doc_idx();
        let removed = self.documents[focused].delete_bookmarked_lines();
        if removed > 0 {
            self.mark_session_dirty();
            self.refresh_search();
            self.set_notice(format!("Deleted {removed} bookmarked line(s)"));
        } else {
            self.set_notice("No bookmarked lines to delete");
        }
    }

    fn clear_bookmarks_active(&mut self) {
        let focused = self.focused_doc_idx();
        let count = self.documents[focused].bookmarks.len();
        self.documents[focused].clear_bookmarks();
        if count > 0 {
            self.mark_session_dirty();
            self.set_notice(format!("Cleared {count} bookmark(s)"));
        }
    }

    pub fn open_search_hit(&mut self, hit: FileSearchHit) {
        match hit.target {
            SearchTarget::OpenTab { doc_id, path, .. } => {
                if let Some(idx) = self.documents.iter().position(|d| d.id == doc_id) {
                    self.active_tab = idx;
                    self.active_pane = EditorPane::Left;
                } else if let Some(p) = path {
                    self.open_path(p);
                }
            }
            SearchTarget::DiskFile { path } => {
                self.open_path(path);
            }
        }
        self.pending_left_cursor = Some((hit.char_start, hit.char_end));
        self.active_pane = EditorPane::Left;
        self.refresh_search();
    }

    fn open_quick_switcher(&mut self) {
        self.quick_switcher.open = true;
        self.quick_switcher.query.clear();
        self.quick_switcher.selected_idx = 0;
        self.quick_switcher.request_focus = true;
    }

    fn selected_text_in_active_doc(&self) -> Option<String> {
        let doc = self.active_doc();
        let (start, end) = doc.selection_char_range?;
        if end <= start {
            return None;
        }
        let b_start = doc.char_to_byte(start);
        let b_end = doc.char_to_byte(end);
        Some(doc.content[b_start..b_end].to_owned())
    }

    fn refresh_search(&mut self) {
        if !self.find_state.open && self.find_state.options.query.is_empty() {
            self.find_state.result.matches.clear();
            self.find_state.result.error = None;
            self.find_state.active_match = None;
            return;
        }
        let focused = self.focused_doc_idx();
        let text = &self.documents[focused].content;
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
            self.set_pending_cursor_for_focused_pane((m.char_start, m.char_end));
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
        let focused = self.focused_doc_idx();
        match replace_match(&self.documents[focused].content, &m, &opts) {
            Ok((updated, caret)) => {
                self.documents[focused].apply_edit(updated, Some(caret));
                self.set_pending_cursor_for_focused_pane((caret, caret));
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
        let focused = self.focused_doc_idx();
        match replace_all(&self.documents[focused].content, &opts) {
            Ok((updated, count)) => {
                if count > 0 {
                    self.documents[focused].apply_edit(updated, None);
                    self.mark_session_dirty();
                    self.refresh_search();
                }
                self.set_notice(format!("Replaced {count} occurrence(s)"));
            }
            Err(err) => self.set_notice(format!("Replace All error: {err}")),
        }
    }

    fn undo_active(&mut self) {
        let focused = self.focused_doc_idx();
        if let Some(caret) = self.documents[focused].perform_undo() {
            self.set_pending_cursor_for_focused_pane((caret, caret));
            self.mark_session_dirty();
            self.refresh_search();
        }
    }

    fn redo_active(&mut self) {
        let focused = self.focused_doc_idx();
        if let Some(caret) = self.documents[focused].perform_redo() {
            self.set_pending_cursor_for_focused_pane((caret, caret));
            self.mark_session_dirty();
            self.refresh_search();
        }
    }

    fn reload_active_from_disk(&mut self) {
        let focused = self.focused_doc_idx();
        match self.documents[focused].reload_from_disk() {
            Ok(()) => {
                let title = self.documents[focused].title.clone();
                self.set_notice(format!("Reloaded {title} from disk"));
                self.mark_session_dirty();
                self.refresh_search();
            }
            Err(err) => self.set_notice(format!("Reload failed: {err}")),
        }
    }

    fn open_command_palette(&mut self) {
        self.command_palette.open = true;
        self.command_palette.query.clear();
        self.command_palette.selected_idx = 0;
        self.command_palette.request_focus = true;
    }

    fn trim_trailing_whitespace(&mut self) {
        let focused = self.focused_doc_idx();
        let trimmed: String = self.documents[focused]
            .content
            .split('\n')
            .map(|line| line.trim_end_matches([' ', '\t']))
            .collect::<Vec<_>>()
            .join("\n");
        if trimmed != self.documents[focused].content {
            self.documents[focused].apply_edit(trimmed, None);
            self.mark_session_dirty();
            self.refresh_search();
            self.set_notice("Trimmed trailing whitespace");
        }
    }

    fn move_lines_up_active(&mut self) {
        let focused = self.focused_doc_idx();
        let range = self.documents[focused].selection_char_range.unwrap_or((
            self.documents[focused].cursor_char_index,
            self.documents[focused].cursor_char_index,
        ));
        let (updated, new_range) = move_lines_up(&self.documents[focused].content, range);
        if updated != self.documents[focused].content {
            self.documents[focused].apply_edit(updated, Some(new_range.1));
            self.set_pending_cursor_for_focused_pane(new_range);
            self.mark_session_dirty();
            self.refresh_search();
        }
    }

    fn move_lines_down_active(&mut self) {
        let focused = self.focused_doc_idx();
        let range = self.documents[focused].selection_char_range.unwrap_or((
            self.documents[focused].cursor_char_index,
            self.documents[focused].cursor_char_index,
        ));
        let (updated, new_range) = move_lines_down(&self.documents[focused].content, range);
        if updated != self.documents[focused].content {
            self.documents[focused].apply_edit(updated, Some(new_range.1));
            self.set_pending_cursor_for_focused_pane(new_range);
            self.mark_session_dirty();
            self.refresh_search();
        }
    }

    fn toggle_line_comment_active(&mut self) {
        let focused = self.focused_doc_idx();
        let lang = self.documents[focused].language.clone();
        if line_comment_prefix(&lang).is_none() {
            self.set_notice(format!("No single-line comment syntax for {lang}"));
            return;
        }
        let range = self.documents[focused].selection_char_range.unwrap_or((
            self.documents[focused].cursor_char_index,
            self.documents[focused].cursor_char_index,
        ));
        let (updated, new_range) =
            toggle_line_comment(&self.documents[focused].content, range, &lang);
        if updated != self.documents[focused].content {
            self.documents[focused].apply_edit(updated, Some(new_range.1));
            self.set_pending_cursor_for_focused_pane(new_range);
            self.mark_session_dirty();
            self.refresh_search();
        }
    }

    fn duplicate_current_line(&mut self) {
        let focused = self.focused_doc_idx();
        let mut updated = self.documents[focused].content.clone();
        let cursor = self.documents[focused].cursor_char_index;
        let byte_pos = char_to_byte_index(&updated, cursor);
        let line_start = updated[..byte_pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line_end = updated[byte_pos..]
            .find('\n')
            .map(|i| byte_pos + i)
            .unwrap_or(updated.len());
        let line_text = updated[line_start..line_end].to_owned();
        let insert_str = format!("\n{line_text}");
        updated.insert_str(line_end, &insert_str);
        let new_caret = cursor + line_text.chars().count() + 1;
        self.documents[focused].apply_edit(updated, Some(new_caret));
        self.set_pending_cursor_for_focused_pane((new_caret, new_caret));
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

    fn set_ui_scale(&mut self, scale: f32) {
        let clamped = if scale.is_finite() {
            (scale * 20.0).round() / 20.0
        } else {
            DEFAULT_UI_SCALE
        }
        .clamp(MIN_UI_SCALE, MAX_UI_SCALE);
        self.settings.ui_scale = clamped;
        let pct = (clamped * 100.0).round() as u32;
        self.set_notice(format!("UI Scale: {pct}%"));
        self.mark_session_dirty();
    }

    fn adjust_ui_scale(&mut self, delta: f32) {
        let next = self.settings.effective_ui_scale() + delta;
        self.set_ui_scale(next);
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let mut actions: Vec<MenuAction> = Vec::new();
        let mut cycle_next_tab = false;
        let mut cycle_prev_tab = false;
        let mut escape_pressed = false;

        // Only intercept Undo/Redo for the document when an editor pane owns focus (or no text input does),
        // so typing in Find, Replace, Sidebar filter, or Plugin Manager fields keeps its own Ctrl+Z.
        let left_editor_id = self
            .documents
            .get(self.active_tab)
            .map(|d| editor_widget_id("left", d.id));
        let right_editor_id = self
            .split_tab
            .and_then(|i| self.documents.get(i))
            .map(|d| editor_widget_id("right", d.id));
        let focused_widget = ctx.memory(|m| m.focused());
        let editor_owns_undo = !ctx.egui_wants_keyboard_input()
            || focused_widget
                .is_some_and(|id| left_editor_id == Some(id) || right_editor_id == Some(id));

        ctx.input_mut(|i| {
            let cmd = Modifiers::COMMAND;
            let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;

            if i.consume_key(Modifiers::NONE, Key::F1) {
                actions.push(MenuAction::OpenHelp(HelpTab::Features));
            }
            if i.consume_key(cmd, Key::N) {
                actions.push(MenuAction::NewTab);
            }
            if i.consume_key(cmd, Key::O) {
                actions.push(MenuAction::OpenFiles);
            }
            if i.consume_key(cmd_shift, Key::T) {
                actions.push(MenuAction::ReopenClosedTab);
            }
            if i.consume_key(cmd_shift, Key::S) {
                actions.push(MenuAction::SaveAs);
            } else if i.consume_key(cmd, Key::S) {
                actions.push(MenuAction::Save);
            }
            if i.consume_key(cmd, Key::W) {
                actions.push(MenuAction::CloseActiveTab);
            }
            if i.consume_key(cmd_shift, Key::F) {
                actions.push(MenuAction::FindInOpenTabs);
            } else if i.consume_key(cmd, Key::F) {
                actions.push(MenuAction::OpenFind);
            }
            if i.consume_key(cmd, Key::H) {
                actions.push(MenuAction::OpenReplace);
            }
            if i.consume_key(cmd_shift, Key::P) {
                actions.push(MenuAction::OpenCommandPalette);
            } else if i.consume_key(cmd, Key::P) {
                actions.push(MenuAction::OpenQuickSwitcher);
            }
            if editor_owns_undo {
                if i.consume_key(cmd_shift, Key::Z) || i.consume_key(cmd, Key::Y) {
                    actions.push(MenuAction::Redo);
                } else if i.consume_key(cmd, Key::Z) {
                    actions.push(MenuAction::Undo);
                }
            }
            if i.consume_key(cmd, Key::B) {
                actions.push(MenuAction::ToggleSidebar);
            }
            if i.consume_key(cmd, Key::Backslash) {
                actions.push(MenuAction::ToggleSplitView);
            }
            if i.consume_key(cmd_shift, Key::M) {
                actions.push(MenuAction::ToggleMarkdownPreview);
            }
            if i.consume_key(cmd_shift, Key::X) {
                actions.push(MenuAction::OpenPluginManager);
            }
            if i.consume_key(cmd, Key::Comma) {
                actions.push(MenuAction::OpenPreferences);
            }
            if i.consume_key(cmd, Key::G) {
                actions.push(MenuAction::OpenGotoLine);
            }
            if i.consume_key(cmd, Key::D) {
                actions.push(MenuAction::DuplicateCurrentLine);
            }
            if i.consume_key(cmd, Key::F2) {
                actions.push(MenuAction::ToggleBookmark);
            } else if i.consume_key(Modifiers::SHIFT, Key::F2) {
                actions.push(MenuAction::PrevBookmark);
            } else if i.consume_key(Modifiers::NONE, Key::F2) {
                actions.push(MenuAction::NextBookmark);
            }
            if i.consume_key(Modifiers::SHIFT, Key::F3) {
                actions.push(MenuAction::FindPrev);
            } else if i.consume_key(Modifiers::NONE, Key::F3) {
                actions.push(MenuAction::FindNext);
            }
            if i.consume_key(Modifiers::ALT, Key::Z) {
                actions.push(MenuAction::ToggleWordWrap);
            }
            if i.consume_key(cmd_shift, Key::Plus) || i.consume_key(cmd_shift, Key::Equals) {
                actions.push(MenuAction::UiScaleUp);
            } else if i.consume_key(cmd, Key::Plus) || i.consume_key(cmd, Key::Equals) {
                actions.push(MenuAction::ZoomIn);
            }
            if i.consume_key(cmd_shift, Key::Minus) {
                actions.push(MenuAction::UiScaleDown);
            } else if i.consume_key(cmd, Key::Minus) {
                actions.push(MenuAction::ZoomOut);
            }
            if i.consume_key(cmd_shift, Key::Num0) {
                actions.push(MenuAction::UiScaleReset);
            } else if i.consume_key(cmd, Key::Num0) {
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
            if self.command_palette.open {
                self.command_palette.open = false;
            } else if self.quick_switcher.open {
                self.quick_switcher.open = false;
            } else if self.help_modal.open {
                self.help_modal.open = false;
            } else if self.preferences_open {
                self.preferences_open = false;
            } else if self.plugin_manager_ui.open {
                self.plugin_manager_ui.open = false;
            } else if self.goto_line_open {
                self.goto_line_open = false;
            } else if self.close_confirm_tab.is_some() {
                self.close_confirm_tab = None;
            } else if self.find_state.open {
                self.find_state.open = false;
            } else if self.search_results.open {
                self.search_results.open = false;
            } else if self.diagnostics.open {
                self.diagnostics.open = false;
            } else if self.diff_view.open {
                self.diff_view.close();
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
            if path.is_dir() {
                self.set_workspace_folder(path);
            } else {
                self.open_path(path);
            }
        }
    }

    fn execute_menu_action(&mut self, action: MenuAction, ctx: &egui::Context) {
        match action {
            MenuAction::NewTab => self.new_tab(),
            MenuAction::OpenFiles => self.open_files_dialog(),
            MenuAction::OpenFolder => self.open_folder_dialog(),
            MenuAction::ReopenClosedTab => {
                self.reopen_closed_tab();
            }
            MenuAction::OpenRecentFile(path) => {
                if path.exists() {
                    self.open_path(path);
                } else {
                    self.settings.recent_files.retain(|p| p != &path);
                    self.mark_session_dirty();
                    self.set_notice(format!("File no longer exists: {}", path.display()));
                }
            }
            MenuAction::ClearRecentFiles => {
                self.settings.recent_files.clear();
                self.mark_session_dirty();
                self.set_notice("Cleared recent files");
            }
            MenuAction::Save => {
                let idx = self.focused_doc_idx();
                self.save_tab(idx);
            }
            MenuAction::SaveAs => {
                let idx = self.focused_doc_idx();
                self.save_tab_as(idx);
            }
            MenuAction::SaveAll => self.save_all(),
            MenuAction::ReloadFromDisk => self.reload_active_from_disk(),
            MenuAction::CloseActiveTab => {
                let idx = self.focused_doc_idx();
                self.request_close_tab(idx);
            }
            MenuAction::CloseAllTabs => self.close_all_tabs(),
            MenuAction::Exit => {
                self.save_session_now();
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            MenuAction::Undo => self.undo_active(),
            MenuAction::Redo => self.redo_active(),
            MenuAction::MoveLinesUp => self.move_lines_up_active(),
            MenuAction::MoveLinesDown => self.move_lines_down_active(),
            MenuAction::ToggleLineComment => self.toggle_line_comment_active(),
            MenuAction::TrimTrailingWhitespace => self.trim_trailing_whitespace(),
            MenuAction::DuplicateCurrentLine => self.duplicate_current_line(),
            MenuAction::OpenPreferences => {
                self.preferences_open = true;
            }
            MenuAction::OpenFind => self.open_find_panel(false),
            MenuAction::OpenReplace => self.open_find_panel(true),
            MenuAction::FindNext => self.find_step(true),
            MenuAction::FindPrev => self.find_step(false),
            MenuAction::FindInOpenTabs => self.open_multi_search_panel(MultiSearchScope::OpenTabs),
            MenuAction::FindInFiles => self.open_multi_search_panel(MultiSearchScope::Directory),
            MenuAction::CompareWithSaved => {
                let idx = self.focused_doc_idx();
                self.diff_view.open_compare_with_saved(idx);
            }
            MenuAction::CompareTabs => {
                let left = self.active_tab;
                let right = self
                    .split_tab
                    .filter(|&i| i < self.documents.len() && i != left)
                    .unwrap_or_else(|| {
                        if self.documents.len() > 1 {
                            (left + 1) % self.documents.len()
                        } else {
                            left
                        }
                    });
                self.diff_view.open_compare_tabs(left, right);
            }
            MenuAction::ToggleBookmark => self.toggle_bookmark_active(),
            MenuAction::NextBookmark => self.jump_bookmark(true),
            MenuAction::PrevBookmark => self.jump_bookmark(false),
            MenuAction::CopyBookmarkedLines => self.copy_bookmarked_lines(ctx),
            MenuAction::DeleteBookmarkedLines => self.delete_bookmarked_lines(),
            MenuAction::ClearBookmarks => self.clear_bookmarks_active(),
            MenuAction::OpenQuickSwitcher => self.open_quick_switcher(),
            MenuAction::OpenCommandPalette => self.open_command_palette(),
            MenuAction::OpenGotoLine => {
                self.goto_line_open = true;
                self.goto_line_input.clear();
                self.focus_goto_input = true;
            }
            MenuAction::ToggleSidebar => self.toggle_sidebar(),
            MenuAction::ToggleSplitView => self.toggle_split_view(),
            MenuAction::ToggleMarkdownPreview => self.toggle_markdown_preview(),
            MenuAction::ToggleDiagnostics => {
                self.diagnostics.open = !self.diagnostics.open;
            }
            MenuAction::ToggleWordWrap => {
                self.settings.word_wrap = !self.settings.word_wrap;
                self.mark_session_dirty();
            }
            MenuAction::ToggleLineNumbers => {
                self.settings.show_line_numbers = !self.settings.show_line_numbers;
                self.mark_session_dirty();
            }
            MenuAction::ToggleShowWhitespace => {
                self.settings.show_whitespace = !self.settings.show_whitespace;
                self.mark_session_dirty();
            }
            MenuAction::SetTheme(theme) => {
                self.settings.set_theme(theme);
                self.set_notice(format!("Theme: {}", theme.label()));
                self.mark_session_dirty();
            }
            MenuAction::CycleTheme => {
                let next = self.settings.resolved_theme().next();
                self.settings.set_theme(next);
                self.set_notice(format!("Theme: {}", next.label()));
                self.mark_session_dirty();
            }
            MenuAction::UiScaleUp => self.adjust_ui_scale(0.10),
            MenuAction::UiScaleDown => self.adjust_ui_scale(-0.10),
            MenuAction::UiScaleReset => self.set_ui_scale(DEFAULT_UI_SCALE),
            MenuAction::SetUiScale(scale) => self.set_ui_scale(scale),
            MenuAction::ZoomIn => self.adjust_zoom(1.0),
            MenuAction::ZoomOut => self.adjust_zoom(-1.0),
            MenuAction::ResetZoom => {
                self.settings.font_size = DEFAULT_FONT_SIZE;
                self.mark_session_dirty();
            }
            MenuAction::SetLineEnding(le) => self.set_line_ending(le),
            MenuAction::SetEncoding(enc) => self.set_encoding(enc),
            MenuAction::SetLanguage(lang) => self.set_language(lang),
            MenuAction::OpenPluginManager => {
                self.plugin_manager.reload();
                self.plugin_manager_ui.open = true;
            }
            MenuAction::ReloadPlugins => {
                self.plugin_manager.reload();
                let count = self.plugin_manager.plugins.len();
                self.set_notice(format!("Verified {count} plugin(s)"));
            }
            MenuAction::RunPluginCommand {
                plugin_id,
                command_id,
            } => self.run_plugin_command_async(&plugin_id, &command_id, ctx),
            MenuAction::OpenHelp(tab) => {
                self.help_modal.open_on(tab);
            }
        }
    }

    fn show_goto_line_modal(&mut self, ctx: &egui::Context) {
        if !self.goto_line_open {
            return;
        }

        let max_line = self.active_doc().line_count();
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
            let char_idx = self.active_doc().line_to_char(target_line);
            self.set_pending_cursor_for_focused_pane((char_idx, char_idx));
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
        let theme = self.settings.resolved_theme();
        if self.applied_theme != Some(theme) {
            ctx.set_theme(if theme.is_dark() {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            });
            ctx.set_visuals(build_egui_visuals(theme));
            self.applied_theme = Some(theme);
        }

        let scale = self.settings.effective_ui_scale();
        if self.applied_ui_scale_bits != Some(scale.to_bits()) {
            // Keep NotepadRS's persisted UI Scale & Editor Zoom shortcuts authoritative.
            ctx.options_mut(|o| o.zoom_with_keyboard = false);
            ctx.set_zoom_factor(scale);
            self.applied_ui_scale_bits = Some(scale.to_bits());
        }

        let doc = self.active_doc();
        let prefix = if doc.is_dirty { "*" } else { "" };
        let title = format!("{prefix}{} - NotepadRS", doc.title);
        if title != self.last_window_title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.last_window_title = title;
        }
    }
}

impl eframe::App for NotepadRsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        self.poll_ipc_requests(&ctx);
        self.poll_background_tasks();
        self.maybe_poll_external_disk_changes();
        self.sync_theme_and_title(&ctx);
        self.handle_shortcuts(&ctx);
        self.handle_dropped_files(&ctx);
        self.maybe_autosave_session();

        // 1. Top Menu Bar
        let menu_action = egui::Panel::top("notepadrs_menu_bar")
            .show(ui, |ui| show_menu_bar(self, ui))
            .inner;
        if let Some(action) = menu_action {
            self.execute_menu_action(action, &ctx);
        }

        let palette = ThemePalette::for_theme(self.settings.resolved_theme());

        // 2. Multi-Tab Bar (with draggable reordering & split-tab indicator)
        let visible_split_tab = if self.settings.split_view {
            self.split_tab
        } else {
            None
        };
        let tab_action = egui::Panel::top("notepadrs_tab_bar")
            .show(ui, |ui| {
                show_tab_bar(
                    &self.documents,
                    self.active_tab,
                    visible_split_tab,
                    &palette,
                    &mut self.tab_drag,
                    ui,
                )
            })
            .inner;
        if let Some(action) = tab_action {
            match action {
                TabAction::Select(idx) => {
                    if idx < self.documents.len() {
                        self.active_tab = idx;
                        self.active_pane = EditorPane::Left;
                        self.refresh_search();
                        self.mark_session_dirty();
                    }
                }
                TabAction::Close(idx) => self.request_close_tab(idx),
                TabAction::CloseOthers(idx) => self.close_other_tabs(idx),
                TabAction::CloseAll => self.close_all_tabs(),
                TabAction::NewTab => self.new_tab(),
                TabAction::Move { from, to } => self.move_tab(from, to),
                TabAction::OpenInSplit(idx) => self.open_tab_in_split(idx),
                TabAction::CopyPath(p) => {
                    ctx.copy_text(p);
                    self.set_notice("Copied full path to clipboard");
                }
            }
        }

        // 2b. External File Modification Banner
        if self.active_doc().externally_modified {
            let doc_title = self.active_doc().title.clone();
            let mut reload_clicked = false;
            let mut keep_clicked = false;
            let banner_bg = palette.banner_bg;
            egui::Panel::top("notepadrs_external_change_banner")
                .frame(egui::Frame::new().fill(banner_bg).inner_margin(6.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "⚠ \"{doc_title}\" was modified on disk outside NotepadRS."
                            ))
                            .strong()
                            .size(12.0),
                        );
                        if ui.small_button("Reload from Disk").clicked() {
                            reload_clicked = true;
                        }
                        if ui.small_button("Keep Mine").clicked() {
                            keep_clicked = true;
                        }
                    });
                });
            if reload_clicked {
                self.reload_active_from_disk();
            } else if keep_clicked {
                let focused = self.focused_doc_idx();
                let current_fp = self.documents[focused]
                    .path
                    .as_deref()
                    .and_then(DiskFingerprint::read);
                self.documents[focused].disk_fingerprint = current_fp;
                self.documents[focused].externally_modified = false;
                self.documents[focused].is_dirty = true;
                self.mark_session_dirty();
            }
        }

        // 3. Dockable Find / Replace Bar
        if self.find_state.open {
            let find_action = egui::Panel::top("notepadrs_find_bar")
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

        // 4. Bottom Status Bar
        let notice = self.current_notice().map(str::to_owned);
        let focused_idx = self.focused_doc_idx();
        let sidebar_open = self.settings.show_sidebar;
        let split_view = self.settings.split_view;
        let markdown_preview = self.settings.markdown_preview;
        let font_size = self.settings.font_size;
        let ui_scale = self.settings.effective_ui_scale();
        let status_action = egui::Panel::bottom("notepadrs_status_bar")
            .show(ui, |ui| {
                show_status_bar(
                    &self.documents[focused_idx],
                    self.highlighter.languages(),
                    font_size,
                    ui_scale,
                    sidebar_open,
                    split_view,
                    markdown_preview,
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
                StatusAction::ToggleSidebar => self.toggle_sidebar(),
                StatusAction::ToggleSplitView => self.toggle_split_view(),
                StatusAction::ToggleMarkdownPreview => self.toggle_markdown_preview(),
                StatusAction::ResetZoom => {
                    self.settings.font_size = DEFAULT_FONT_SIZE;
                    self.mark_session_dirty();
                }
                StatusAction::SetUiScale(scale) => self.set_ui_scale(scale),
                StatusAction::OpenHelp => self.help_modal.open_on(HelpTab::Features),
            }
        }

        // 4b. Bottom Diagnostics / Plugin Output Panel
        if self.diagnostics.open {
            let dark_mode = self.settings.dark_mode;
            let diag_action = egui::Panel::bottom("notepadrs_diagnostics_panel")
                .resizable(true)
                .default_size(170.0)
                .min_size(90.0)
                .show(ui, |ui| {
                    show_diagnostics_panel(&self.diagnostics, dark_mode, ui)
                })
                .inner;
            if let Some(action) = diag_action {
                match action {
                    DiagnosticsAction::JumpTo { line, col } => {
                        let char_idx = line_col_to_char_index(
                            &self.active_doc().content,
                            line as usize,
                            col as usize,
                        );
                        self.set_pending_cursor_for_focused_pane((char_idx, char_idx));
                    }
                    DiagnosticsAction::Clear => {
                        self.diagnostics.items.clear();
                        self.diagnostics.source_plugin.clear();
                    }
                    DiagnosticsAction::Close => {
                        self.diagnostics.open = false;
                    }
                }
            }
        }

        // 5. Bottom Search Results Panel (Find in Open Tabs / Find in Files)
        if self.search_results.open {
            let ws_root = self.settings.workspace_root.clone();
            let dark_mode = self.settings.dark_mode;
            let active_progress = self.active_search_progress.as_ref().map(|p| {
                (
                    self.active_search_label.as_deref().unwrap_or("Working"),
                    p.as_ref(),
                )
            });
            let search_action = egui::Panel::bottom("notepadrs_search_results")
                .resizable(true)
                .default_size(210.0)
                .min_size(110.0)
                .show(ui, |ui| {
                    show_search_results_panel(
                        &mut self.search_results,
                        ws_root.as_ref(),
                        active_progress,
                        dark_mode,
                        ui,
                    )
                })
                .inner;
            if let Some(action) = search_action {
                match action {
                    SearchResultsAction::RunSearch => self.run_multi_search_async(&ctx),
                    SearchResultsAction::ReplaceInOpenTabs => self.replace_in_open_tabs(),
                    SearchResultsAction::PreviewReplaceInFiles => {
                        self.preview_replace_in_files_async(&ctx)
                    }
                    SearchResultsAction::ConfirmReplaceInFiles => {
                        self.confirm_replace_in_files_async(&ctx)
                    }
                    SearchResultsAction::CancelTask => self.cancel_active_search(),
                    SearchResultsAction::PickDirectory => {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            self.search_results.directory_input = dir.display().to_string();
                        }
                    }
                    SearchResultsAction::OpenHit(hit) => self.open_search_hit(hit),
                    SearchResultsAction::Close => self.search_results.open = false,
                }
            }
        }

        // 6. Left Notes & Folder Sidebar
        if self.settings.show_sidebar {
            let focused_idx = self.focused_doc_idx();
            let sidebar_action = egui::Panel::left("notepadrs_sidebar")
                .resizable(true)
                .default_size(235.0)
                .min_size(165.0)
                .max_size(460.0)
                .show(ui, |ui| {
                    show_sidebar(
                        &mut self.sidebar,
                        &self.documents,
                        focused_idx,
                        &palette,
                        ui,
                    )
                })
                .inner;
            if let Some(action) = sidebar_action {
                match action {
                    SidebarAction::OpenFolderDialog => self.open_folder_dialog(),
                    SidebarAction::SelectTab(idx) => {
                        if idx < self.documents.len() {
                            self.active_tab = idx;
                            self.active_pane = EditorPane::Left;
                            self.refresh_search();
                            self.mark_session_dirty();
                        }
                    }
                    SidebarAction::OpenFile(path) => self.open_path(path),
                    SidebarAction::CreateNoteInFolder(path) => self.create_note_in_folder(path),
                    SidebarAction::NewScratchpad => self.new_tab(),
                    SidebarAction::Refresh => {
                        self.sidebar.refresh();
                        self.set_notice("Refreshed folder tree");
                    }
                }
            }
        }

        // 7. Right Live Markdown Preview Pane (optional)
        if self.settings.markdown_preview {
            let focused_idx = self.focused_doc_idx();
            let font_size = self.settings.font_size;

            let mut close_preview = false;
            let preview_action = egui::Panel::right("notepadrs_markdown_preview")
                .resizable(true)
                .default_size(420.0)
                .min_size(220.0)
                .show(ui, |ui| {
                    let doc = &self.documents[focused_idx];
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Markdown Preview — {}", doc.title))
                                .strong()
                                .size(12.0),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button("×")
                                .on_hover_text("Close Preview")
                                .clicked()
                            {
                                close_preview = true;
                            }
                        });
                    });
                    ui.separator();
                    show_markdown_preview(
                        &doc.content,
                        &mut self.highlighter,
                        &palette,
                        &self.settings.syntax_theme,
                        font_size,
                        ui,
                    )
                })
                .inner;

            if close_preview {
                self.toggle_markdown_preview();
            } else if let Some(MarkdownPreviewAction::ToggleTaskCheckbox(task_idx)) = preview_action
            {
                if let Some(updated) =
                    toggle_markdown_task_checkbox(&self.documents[focused_idx].content, task_idx)
                {
                    self.documents[focused_idx].apply_edit(updated, None);
                    self.mark_session_dirty();
                    if self.find_state.open {
                        self.refresh_search();
                    }
                }
            }
        }

        // 8. Right Split View Editor Pane (optional; hidden while Compare / Diff View is active)
        let syntax_theme = self.settings.syntax_theme.clone();
        let font_family = self.settings.font_family.to_egui();
        let word_wrap = self.settings.word_wrap;
        let show_line_numbers = self.settings.show_line_numbers;
        let show_whitespace = self.settings.show_whitespace;
        let font_size = self.settings.font_size;
        let tab_width = self.settings.tab_width;
        let insert_spaces = self.settings.insert_spaces;
        let active_match = if self.find_state.open {
            self.find_state.active_match
        } else {
            None
        };

        if self.settings.split_view && !self.diff_view.open {
            let right_idx = self
                .split_tab
                .filter(|&i| i < self.documents.len())
                .unwrap_or(self.active_tab);
            self.split_tab = Some(right_idx);

            let tab_titles: Vec<(usize, String, bool)> = self
                .documents
                .iter()
                .enumerate()
                .map(|(i, d)| (i, d.title.clone(), d.is_dirty))
                .collect();
            let right_focused = self.active_pane == EditorPane::Right;
            let right_active_match = if right_focused { active_match } else { None };

            let mut select_right_tab = None;
            let mut do_swap = false;
            let mut do_close_split = false;

            let right_res = egui::Panel::right("notepadrs_split_pane")
                .resizable(true)
                .default_size(440.0)
                .min_size(220.0)
                .show(ui, |ui| {
                    // Compact pane header bar for selecting right-pane tab, swapping, or closing split
                    ui.horizontal(|ui| {
                        let indicator_color = if right_focused {
                            palette.split_accent
                        } else {
                            ui.visuals().weak_text_color()
                        };
                        ui.label(
                            RichText::new("Right View:")
                                .size(11.5)
                                .strong()
                                .color(indicator_color),
                        );
                        let current_label = format!(
                            "{}{}",
                            if tab_titles[right_idx].2 { "● " } else { "" },
                            tab_titles[right_idx].1
                        );
                        egui::ComboBox::from_id_salt("split_right_tab_selector")
                            .selected_text(RichText::new(current_label).size(12.0))
                            .show_ui(ui, |ui| {
                                for (idx, title, dirty) in &tab_titles {
                                    let label =
                                        format!("{}{}", if *dirty { "● " } else { "" }, title);
                                    if ui.selectable_label(*idx == right_idx, label).clicked() {
                                        select_right_tab = Some(*idx);
                                    }
                                }
                            });

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button("×")
                                .on_hover_text("Close Split View (Ctrl+\\)")
                                .clicked()
                            {
                                do_close_split = true;
                            }
                            if ui
                                .small_button("⇄")
                                .on_hover_text("Swap Left and Right Views")
                                .clicked()
                            {
                                do_swap = true;
                            }
                        });
                    });
                    ui.separator();

                    let right_matches: &[_] = if self.find_state.open && right_focused {
                        &self.find_state.result.matches
                    } else {
                        &[]
                    };
                    let doc = &mut self.documents[right_idx];
                    if should_use_large_file_view(doc) {
                        show_large_file_view(
                            "right",
                            doc,
                            &palette,
                            font_family.clone(),
                            show_line_numbers,
                            font_size,
                            right_matches,
                            right_active_match,
                            &mut self.pending_right_cursor,
                            ui,
                        )
                    } else {
                        show_editor(
                            "right",
                            doc,
                            &mut self.highlighter,
                            &palette,
                            &syntax_theme,
                            font_family.clone(),
                            word_wrap,
                            show_line_numbers,
                            show_whitespace,
                            font_size,
                            tab_width,
                            insert_spaces,
                            right_matches,
                            right_active_match,
                            &mut self.pending_right_cursor,
                            ui,
                        )
                    }
                })
                .inner;

            if right_res.interacted {
                self.active_pane = EditorPane::Right;
            }
            if right_res.bookmark_toggled {
                self.mark_session_dirty();
            }
            if right_res.text_changed {
                self.documents[right_idx].is_dirty = true;
                self.mark_session_dirty();
                if self.find_state.open {
                    self.refresh_search();
                }
            }
            if let Some(new_right) = select_right_tab {
                self.split_tab = Some(new_right);
                self.active_pane = EditorPane::Right;
                self.refresh_search();
            }
            if do_swap {
                self.swap_split_panes();
            }
            if do_close_split {
                self.toggle_split_view();
            }
        }

        // 9. Central Area: Diff / Compare View OR Primary (Left) Code Editor
        let left_focused = !self.settings.split_view || self.active_pane == EditorPane::Left;
        let left_active_match = if left_focused && self.find_state.open {
            self.find_state.active_match
        } else {
            None
        };

        let editor_res = egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(ui.style()).inner_margin(0.0))
            .show(ui, |ui| {
                if self.diff_view.open {
                    show_diff_view(
                        ui,
                        &mut self.diff_view,
                        &self.documents,
                        &palette,
                        font_size,
                        font_family,
                    );
                    return None;
                }
                let left_matches: &[_] = if self.find_state.open && left_focused {
                    &self.find_state.result.matches
                } else {
                    &[]
                };
                let doc = &mut self.documents[self.active_tab];
                if should_use_large_file_view(doc) {
                    Some(show_large_file_view(
                        "left",
                        doc,
                        &palette,
                        font_family,
                        show_line_numbers,
                        font_size,
                        left_matches,
                        left_active_match,
                        &mut self.pending_left_cursor,
                        ui,
                    ))
                } else {
                    Some(show_editor(
                        "left",
                        doc,
                        &mut self.highlighter,
                        &palette,
                        &syntax_theme,
                        font_family,
                        word_wrap,
                        show_line_numbers,
                        show_whitespace,
                        font_size,
                        tab_width,
                        insert_spaces,
                        left_matches,
                        left_active_match,
                        &mut self.pending_left_cursor,
                        ui,
                    ))
                }
            })
            .inner;

        if let Some(editor_res) = editor_res {
            if editor_res.interacted {
                self.active_pane = EditorPane::Left;
            }
            if editor_res.bookmark_toggled {
                self.mark_session_dirty();
            }
            if editor_res.text_changed {
                self.documents[self.active_tab].is_dirty = true;
                self.mark_session_dirty();
                if self.find_state.open {
                    self.refresh_search();
                }
            }
        }

        // 10. Floating Dialogs / Palettes
        if let Some(cp_action) = show_command_palette(
            &mut self.command_palette,
            &self.plugin_manager,
            self.settings.dark_mode,
            &ctx,
        ) {
            self.execute_menu_action(cp_action, &ctx);
        }
        if let Some(qs_action) = show_quick_switcher(
            &mut self.quick_switcher,
            &self.documents,
            self.settings.workspace_root.as_deref(),
            &self.sidebar.flat_files,
            self.settings.dark_mode,
            &ctx,
        ) {
            match qs_action {
                QuickSwitchAction::SelectTab(idx) => {
                    if idx < self.documents.len() {
                        self.active_tab = idx;
                        self.active_pane = EditorPane::Left;
                        self.refresh_search();
                        self.mark_session_dirty();
                    }
                }
                QuickSwitchAction::OpenFile(path) => self.open_path(path),
            }
        }
        if let Some(pm_action) = show_plugin_manager(
            &mut self.plugin_manager_ui,
            &self.plugin_manager,
            &palette,
            &ctx,
        ) {
            match pm_action {
                PluginManagerAction::InstallFolderDialog => {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        match self.plugin_manager.install_from_folder(&dir) {
                            Ok(id) => self.set_notice(format!(
                                "Installed `{id}` (review capabilities & click Approve)"
                            )),
                            Err(err) => self.set_notice(format!("Install blocked: {err}")),
                        }
                    }
                }
                PluginManagerAction::Reload => {
                    self.plugin_manager.reload();
                    self.set_notice("Reloaded & verified plugins");
                }
                PluginManagerAction::SetDeveloperMode(enabled) => {
                    self.plugin_manager.set_developer_mode(enabled);
                }
                PluginManagerAction::Approve(id) => match self.plugin_manager.approve_plugin(&id) {
                    Ok(()) => self.set_notice(format!("Approved & pinned `{id}`")),
                    Err(err) => self.set_notice(format!("Approval failed: {err}")),
                },
                PluginManagerAction::SetEnabled { plugin_id, enabled } => {
                    let _ = self.plugin_manager.set_enabled(&plugin_id, enabled);
                }
                PluginManagerAction::Revoke(id) => {
                    let _ = self.plugin_manager.revoke_plugin(&id);
                    self.set_notice(format!("Revoked trust for `{id}`"));
                }
                PluginManagerAction::RunCommand {
                    plugin_id,
                    command_id,
                } => self.run_plugin_command_async(&plugin_id, &command_id, &ctx),
                PluginManagerAction::AddRegistry(reg) => {
                    let name = reg.name.clone();
                    match self.plugin_manager.add_registry(reg) {
                        Ok(()) => self.set_notice(format!("Added signed registry \"{name}\"")),
                        Err(err) => self.set_notice(format!("Registry rejected: {err}")),
                    }
                }
                PluginManagerAction::RemoveRegistry(idx) => {
                    self.plugin_manager.remove_registry(idx);
                    self.set_notice("Removed signed registry");
                }
                PluginManagerAction::RefreshRegistries => {
                    self.spawn_refresh_registries(&ctx);
                }
                PluginManagerAction::InstallFromRegistry {
                    registry_source,
                    entry,
                } => {
                    self.spawn_install_from_registry(registry_source, *entry, &ctx);
                }
            }
        }
        if self.preferences_open {
            let themes = self.highlighter.themes();
            if show_preferences_modal(&mut self.preferences_open, &mut self.settings, themes, &ctx)
            {
                self.mark_session_dirty();
            }
        }
        show_help_modal(&mut self.help_modal, &palette, &ctx);
        self.show_goto_line_modal(&ctx);
        self.show_close_confirm_modal(&ctx);

        // Request gentle wake-ups for pending autosaves, running background workers, or disk checks.
        // Single-instance IPC uses an event-driven `ctx.request_repaint()` hook (zero idle polling).
        if self.plugin_running
            || self.plugin_manager_ui.busy_status.is_some()
            || self.active_search_progress.is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(100));
        } else if self.session_dirty {
            ctx.request_repaint_after(SESSION_DEBOUNCE);
        } else if self.active_doc().path.is_some() {
            ctx.request_repaint_after(DISK_POLL_INTERVAL);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Notepad++-style guarantee: never lose open scratchpads or unsaved edits on exit.
        self.save_session_now();
    }
}

/// Converts a 1-based `(line, col)` coordinate (as emitted by plugin diagnostics) to a
/// character offset in `text`, clamped safely to the line/document bounds.
fn line_col_to_char_index(text: &str, line: usize, col: usize) -> usize {
    let line_start = line_to_char_index(text, line.max(1));
    let byte_start = char_to_byte_index(text, line_start);
    let rest = &text[byte_start..];
    let line_len_chars = rest
        .find('\n')
        .map(|b| rest[..b].chars().count())
        .unwrap_or_else(|| rest.chars().count());
    let offset = col.saturating_sub(1).min(line_len_chars);
    line_start + offset
}

fn read_first_line_hint(path: &std::path::Path) -> String {
    use std::io::Read;
    let Ok(file) = fs::File::open(path) else {
        return String::new();
    };
    let mut buf = Vec::with_capacity(512);
    if file.take(512).read_to_end(&mut buf).is_err() {
        return String::new();
    }
    let text = String::from_utf8_lossy(&buf);
    text.lines().next().unwrap_or("").to_owned()
}

fn remap_index_after_move(idx: usize, from: usize, to: usize) -> usize {
    if idx == from {
        to
    } else if from < to && idx > from && idx <= to {
        idx - 1
    } else if to < from && idx >= to && idx < from {
        idx + 1
    } else {
        idx
    }
}

fn remap_index_after_remove(idx: usize, removed: usize, new_len: usize) -> usize {
    if idx >= new_len {
        new_len.saturating_sub(1)
    } else if removed < idx {
        idx.saturating_sub(1)
    } else {
        idx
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
            let mut app = NotepadRsApp::new(vec![], store.clone());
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
        let restored = NotepadRsApp::new(vec![], store);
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
        let mut app = NotepadRsApp::new(vec![], store);
        app.active_doc_mut().content = "first\nsecond\nthird".to_owned();
        app.active_doc_mut().cursor_char_index = 8; // inside "second"
        app.duplicate_current_line();
        assert_eq!(app.active_doc().content, "first\nsecond\nsecond\nthird");
    }

    #[test]
    fn move_tab_reorders_and_preserves_active_and_split_indices() {
        let dir = tempdir().unwrap();
        let store = SessionStore::with_root(dir.path().join("session"));
        let mut app = NotepadRsApp::new(vec![], store);
        app.new_tab();
        app.new_tab();
        // Tabs: [new 1, new 2, new 3], active = 2 (new 3)
        app.open_tab_in_split(0); // split = 0 (new 1)
        assert_eq!(app.documents[app.active_tab].title, "new 3");
        assert_eq!(app.documents[app.split_tab.unwrap()].title, "new 1");

        // Drag "new 3" (index 2) to index 0
        app.move_tab(2, 0);
        let titles: Vec<&str> = app.documents.iter().map(|d| d.title.as_str()).collect();
        assert_eq!(titles, vec!["new 3", "new 1", "new 2"]);
        assert_eq!(app.active_tab, 0);
        assert_eq!(app.split_tab, Some(1));
    }

    #[test]
    fn workspace_note_creation_and_multi_search_jump_work() {
        let dir = tempdir().unwrap();
        let ws = dir.path().join("notes_ws");
        fs::create_dir(&ws).unwrap();
        let store = SessionStore::with_root(dir.path().join("session"));

        let mut app = NotepadRsApp::new(vec![], store);
        app.set_workspace_folder(ws.clone());
        assert!(app.settings.show_sidebar);

        let note_path = ws.join("ideas.md");
        app.create_note_in_folder(note_path.clone());
        assert!(note_path.exists());
        assert_eq!(app.active_doc().language, "Markdown");

        app.active_doc_mut().content = "# Ideas\n- Build split view\n".to_owned();
        app.search_results.scope = MultiSearchScope::OpenTabs;
        app.search_results.options.query = "split view".to_owned();
        app.run_multi_search();

        let report = app.search_results.report.clone().unwrap();
        assert_eq!(report.hits.len(), 1);
        app.open_search_hit(report.hits[0].clone());
        assert_eq!(
            app.pending_left_cursor,
            Some((report.hits[0].char_start, report.hits[0].char_end))
        );
    }

    #[test]
    fn create_note_in_folder_rejects_path_traversal() {
        let dir = tempdir().unwrap();
        let ws = dir.path().join("notes_ws");
        fs::create_dir(&ws).unwrap();
        let store = SessionStore::with_root(dir.path().join("session"));

        let mut app = NotepadRsApp::new(vec![], store);
        app.set_workspace_folder(ws.clone());

        let escaped = ws.join("../escaped.md");
        app.create_note_in_folder(escaped);
        assert!(!dir.path().join("escaped.md").exists());
    }

    #[test]
    fn reopen_closed_tab_restores_scratchpads_and_disk_tabs() {
        let dir = tempdir().unwrap();
        let store = SessionStore::with_root(dir.path().join("session"));
        let disk_file = dir.path().join("alpha.rs");
        fs::write(&disk_file, "fn alpha() {}\n").unwrap();

        let mut app = NotepadRsApp::new(vec![], store);
        app.open_path(disk_file.clone());
        assert_eq!(app.settings.recent_files, vec![disk_file.clone()]);

        app.new_tab();
        app.active_doc_mut().content = "scratchpad note".to_owned();
        app.active_doc_mut().is_dirty = true;

        // Close scratchpad, then close disk tab
        app.force_close_tab(1);
        app.force_close_tab(0);
        assert!(app.has_closed_tabs());
        assert_eq!(app.documents.len(), 1);
        assert!(app.active_doc().content.is_empty());

        // Reopen most recently closed (disk tab)
        assert!(app.reopen_closed_tab());
        assert_eq!(app.active_doc().path.as_deref(), Some(disk_file.as_path()));
        assert_eq!(app.active_doc().content, "fn alpha() {}\n");

        // Reopen scratchpad
        assert!(app.reopen_closed_tab());
        assert!(app.active_doc().path.is_none());
        assert_eq!(app.active_doc().content, "scratchpad note");
        assert!(!app.has_closed_tabs());
    }
}
