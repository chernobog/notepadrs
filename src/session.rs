use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::document::{Document, LineEnding, TextEncoding};
use crate::fs_util::{
    atomic_write_private, ensure_private_dir, is_safe_single_filename, read_regular_file_bounded,
};

const MAX_SESSION_JSON_BYTES: u64 = 4 * 1024 * 1024;
const MAX_BACKUP_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Font family choice for the code/note editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EditorFontFamily {
    #[default]
    Monospace,
    Proportional,
}

impl EditorFontFamily {
    pub fn label(self) -> &'static str {
        match self {
            Self::Monospace => "Monospace",
            Self::Proportional => "Proportional",
        }
    }

    pub fn to_egui(self) -> egui::FontFamily {
        match self {
            Self::Monospace => egui::FontFamily::Monospace,
            Self::Proportional => egui::FontFamily::Proportional,
        }
    }
}

/// Application-wide visual theme controlling window chrome, panels, gutters, and accents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AppTheme {
    Light,
    #[default]
    Dark,
    PureBlack,
    AbyssBlue,
}

impl AppTheme {
    pub const ALL: &'static [Self] = &[Self::Light, Self::Dark, Self::PureBlack, Self::AbyssBlue];

    pub fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::PureBlack => "Midnight Oblivion",
            Self::AbyssBlue => "Abyssal Bliss",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::PureBlack => "Midnight Oblivion",
            Self::AbyssBlue => "Abyssal Bliss",
        }
    }

    /// Returns `true` for any dark-surface theme (used for syntax highlighting polarity and high-contrast badges).
    pub fn is_dark(self) -> bool {
        !matches!(self, Self::Light)
    }

    /// Cycles through the available themes in order.
    pub fn next(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::PureBlack,
            Self::PureBlack => Self::AbyssBlue,
            Self::AbyssBlue => Self::Light,
        }
    }
}

/// Supported global UI zoom/scale bounds (`75%` to `200%`).
pub const MIN_UI_SCALE: f32 = 0.75;
pub const MAX_UI_SCALE: f32 = 2.0;
pub const DEFAULT_UI_SCALE: f32 = 1.0;

/// Maximum number of recent file paths persisted in `session.json`.
pub const MAX_RECENT_FILES: usize = 15;

/// Persisted UI preferences saved alongside open tabs.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub word_wrap: bool,
    pub dark_mode: bool,
    pub theme: Option<AppTheme>,
    pub ui_scale: f32,
    pub font_size: f32,
    pub show_line_numbers: bool,
    pub show_sidebar: bool,
    pub workspace_root: Option<PathBuf>,
    pub split_view: bool,
    pub markdown_preview: bool,
    pub tab_width: usize,
    pub insert_spaces: bool,
    pub syntax_theme: String,
    pub font_family: EditorFontFamily,
    pub show_whitespace: bool,
    pub recent_files: Vec<PathBuf>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            word_wrap: false,
            dark_mode: true,
            theme: None,
            ui_scale: DEFAULT_UI_SCALE,
            font_size: 14.0,
            show_line_numbers: true,
            show_sidebar: false,
            workspace_root: None,
            split_view: false,
            markdown_preview: false,
            tab_width: 4,
            insert_spaces: true,
            syntax_theme: "Auto".to_owned(),
            font_family: EditorFontFamily::Monospace,
            show_whitespace: false,
            recent_files: Vec::new(),
        }
    }
}

impl AppSettings {
    /// Returns the active `AppTheme`, migrating legacy `dark_mode`-only session files smoothly.
    pub fn resolved_theme(&self) -> AppTheme {
        self.theme.unwrap_or(if self.dark_mode {
            AppTheme::Dark
        } else {
            AppTheme::Light
        })
    }

    /// Updates both `theme` and legacy `dark_mode` together.
    pub fn set_theme(&mut self, theme: AppTheme) {
        self.theme = Some(theme);
        self.dark_mode = theme.is_dark();
    }

    /// Returns a finite, clamped UI scale factor (`0.75..=2.0`).
    pub fn effective_ui_scale(&self) -> f32 {
        if self.ui_scale.is_finite() {
            self.ui_scale.clamp(MIN_UI_SCALE, MAX_UI_SCALE)
        } else {
            DEFAULT_UI_SCALE
        }
    }

    /// Adds a path to the front of `recent_files`, deduplicating and capping at `MAX_RECENT_FILES`.
    pub fn record_recent_file(&mut self, path: PathBuf) {
        if !is_safe_recent_path(&path) {
            return;
        }
        self.recent_files.retain(|p| p != &path);
        self.recent_files.insert(0, path);
        self.recent_files.truncate(MAX_RECENT_FILES);
    }

    /// Removes invalid or over-limit entries after deserializing from disk.
    pub fn sanitize(&mut self) {
        let resolved = self.resolved_theme();
        self.theme = Some(resolved);
        self.dark_mode = resolved.is_dark();
        self.ui_scale = self.effective_ui_scale();
        if !self.font_size.is_finite() {
            self.font_size = 14.0;
        } else {
            self.font_size = self.font_size.clamp(9.0, 36.0);
        }

        self.recent_files.retain(|p| is_safe_recent_path(p));
        let mut deduped = Vec::with_capacity(self.recent_files.len().min(MAX_RECENT_FILES));
        for path in self.recent_files.drain(..) {
            if !deduped.contains(&path) {
                deduped.push(path);
                if deduped.len() >= MAX_RECENT_FILES {
                    break;
                }
            }
        }
        self.recent_files = deduped;
    }
}

fn is_safe_recent_path(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    !raw.is_empty() && !raw.chars().any(|c| c == '\0' || c.is_control())
}

/// Serialized representation of a single open tab.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionTab {
    pub id: u64,
    pub title: String,
    pub path: Option<PathBuf>,
    pub backup_filename: Option<String>,
    pub is_dirty: bool,
    pub line_ending: LineEnding,
    pub encoding: TextEncoding,
    pub language: String,
    pub cursor_char_index: usize,
    #[serde(default)]
    pub bookmarks: Vec<usize>,
}

/// Full persisted Notepad++-style session snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionState {
    pub active_tab: usize,
    pub next_tab_id: u64,
    pub next_untitled_number: usize,
    pub settings: AppSettings,
    pub tabs: Vec<SessionTab>,
}

/// Restored application state loaded from disk on startup.
#[derive(Debug)]
pub struct RestoredSession {
    pub documents: Vec<Document>,
    pub active_tab: usize,
    pub next_tab_id: u64,
    pub next_untitled_number: usize,
    pub settings: AppSettings,
}

/// Manages session persistence and scratchpad backups in a dedicated directory.
#[derive(Debug, Clone)]
pub struct SessionStore {
    root_dir: PathBuf,
}

impl SessionStore {
    /// Creates a `SessionStore` using the platform-standard application data directory.
    pub fn default_location() -> Self {
        let root_dir = ProjectDirs::from("io", "notepadrs", "notepadrs")
            .map(|dirs| dirs.data_local_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".notepadrs_session"));
        Self { root_dir }
    }

    /// Creates a `SessionStore` rooted at a specific directory (useful for tests or portable mode).
    pub fn with_root(root_dir: PathBuf) -> Self {
        Self { root_dir }
    }

    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    fn session_file(&self) -> PathBuf {
        self.root_dir.join("session.json")
    }

    fn backups_dir(&self) -> PathBuf {
        self.root_dir.join("backups")
    }

    /// Saves all open tabs (including unsaved scratchpads and dirty edits) atomically
    /// with owner-only permissions on Unix.
    pub fn save(
        &self,
        documents: &[Document],
        active_tab: usize,
        next_tab_id: u64,
        next_untitled_number: usize,
        settings: &AppSettings,
    ) -> io::Result<()> {
        let backups_dir = self.backups_dir();
        ensure_private_dir(&backups_dir)?;

        let mut session_tabs = Vec::with_capacity(documents.len());
        let mut active_backups = Vec::new();

        for doc in documents {
            let backup_filename = if doc.needs_backup() {
                let filename = format!("tab_{}.txt", doc.id);
                let backup_path = backups_dir.join(&filename);
                atomic_write_private(&backup_path, doc.content.as_bytes())?;
                active_backups.push(filename.clone());
                Some(filename)
            } else {
                None
            };

            session_tabs.push(SessionTab {
                id: doc.id,
                title: doc.title.clone(),
                path: doc.path.clone(),
                backup_filename,
                is_dirty: doc.is_dirty,
                line_ending: doc.line_ending,
                encoding: doc.encoding,
                language: doc.language.clone(),
                cursor_char_index: doc.cursor_char_index,
                bookmarks: doc.bookmarks.iter().copied().collect(),
            });
        }

        // Prune stale backup files from closed or saved tabs.
        if let Ok(entries) = fs::read_dir(&backups_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if is_valid_backup_filename(&name) && !active_backups.contains(&name) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }

        let state = SessionState {
            active_tab: active_tab.min(documents.len().saturating_sub(1)),
            next_tab_id,
            next_untitled_number,
            settings: settings.clone(),
            tabs: session_tabs,
        };

        let json = serde_json::to_string_pretty(&state)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        atomic_write_private(&self.session_file(), json.as_bytes())?;
        Ok(())
    }

    /// Loads the previous session, restoring both unsaved scratchpads and disk-backed files.
    pub fn load(&self) -> Option<RestoredSession> {
        let raw_bytes =
            read_regular_file_bounded(&self.session_file(), MAX_SESSION_JSON_BYTES).ok()?;
        let raw = String::from_utf8(raw_bytes).ok()?;
        let state: SessionState = serde_json::from_str(&raw).ok()?;

        let backups_dir = self.backups_dir();
        let mut documents = Vec::new();

        for tab in state.tabs {
            let content = if let Some(ref backup_name) = tab.backup_filename {
                // Strictly validate backup_filename to prevent arbitrary file reads via crafted session.json.
                if !is_valid_backup_filename(backup_name) {
                    continue;
                }
                let backup_path = backups_dir.join(backup_name);
                read_regular_file_bounded(&backup_path, MAX_BACKUP_FILE_BYTES)
                    .ok()
                    .and_then(|b| String::from_utf8(b).ok())
            } else if let Some(ref disk_path) = tab.path {
                Document::open_from_path(tab.id, disk_path.clone(), tab.language.clone())
                    .ok()
                    .map(|d| d.content)
            } else {
                Some(String::new())
            };

            let Some(content) = content else {
                // Skip files that were deleted externally while clean or had invalid backup refs.
                continue;
            };

            let disk_fingerprint = tab
                .path
                .as_deref()
                .and_then(crate::document::DiskFingerprint::read);
            let bookmarks = tab.bookmarks.into_iter().filter(|&l| l >= 1).collect();
            documents.push(Document::from_restored(
                tab.id,
                tab.title,
                tab.path,
                content,
                tab.is_dirty,
                tab.line_ending,
                tab.encoding,
                tab.language,
                tab.cursor_char_index,
                disk_fingerprint,
                bookmarks,
            ));
        }

        if documents.is_empty() {
            return None;
        }

        let active_tab = state.active_tab.min(documents.len().saturating_sub(1));
        let max_id = documents.iter().map(|d| d.id).max().unwrap_or(0);
        let mut settings = state.settings;
        settings.sanitize();

        Some(RestoredSession {
            documents,
            active_tab,
            next_tab_id: state.next_tab_id.max(max_id + 1),
            next_untitled_number: state.next_untitled_number.max(1),
            settings,
        })
    }
}

/// Validates that a session backup filename strictly matches `tab_<digits>.txt`.
fn is_valid_backup_filename(name: &str) -> bool {
    if !is_safe_single_filename(name) {
        return false;
    }
    let Some(rest) = name.strip_prefix("tab_") else {
        return false;
    };
    let Some(digits) = rest.strip_suffix(".txt") else {
        return false;
    };
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn saves_and_restores_unsaved_scratchpads_and_disk_files() {
        let dir = tempdir().unwrap();
        let store = SessionStore::with_root(dir.path().join("session"));

        // 1. Unsaved scratchpad with text (classic Notepad++ behavior!)
        let mut scratch = Document::new_untitled(1, 1);
        scratch.content = "Quick meeting notes:\n- Ship NotepadRS MVP".to_owned();
        scratch.cursor_char_index = 12;

        // 2. Clean disk-backed file
        let disk_path = dir.path().join("hello.rs");
        fs::write(&disk_path, "fn main() {}\n").unwrap();
        let disk_doc = Document::open_from_path(2, disk_path.clone(), "Rust".to_owned()).unwrap();

        // 3. Modified disk-backed file (unsaved edits should survive restart)
        let dirty_path = dir.path().join("notes.md");
        fs::write(&dirty_path, "# Original\n").unwrap();
        let mut dirty_doc =
            Document::open_from_path(3, dirty_path.clone(), "Markdown".to_owned()).unwrap();
        dirty_doc.content = "# Original\nUpdated in memory!".to_owned();
        dirty_doc.is_dirty = true;

        let mut settings = AppSettings {
            word_wrap: true,
            dark_mode: false,
            font_size: 16.0,
            show_line_numbers: true,
            show_whitespace: true,
            ..Default::default()
        };
        settings.record_recent_file(disk_path.clone());
        settings.record_recent_file(dirty_path.clone());
        settings.record_recent_file(disk_path.clone()); // moves to front without duplicate

        store
            .save(&[scratch, disk_doc, dirty_doc], 2, 4, 2, &settings)
            .unwrap();

        let restored = store.load().expect("session should restore");
        assert_eq!(restored.documents.len(), 3);
        assert_eq!(restored.active_tab, 2);
        assert_eq!(restored.next_tab_id, 4);
        assert!(restored.settings.word_wrap);
        assert!(!restored.settings.dark_mode);
        assert_eq!(restored.settings.font_size, 16.0);
        assert!(restored.settings.show_whitespace);
        assert_eq!(restored.settings.recent_files, vec![disk_path, dirty_path]);

        assert_eq!(
            restored.documents[0].content,
            "Quick meeting notes:\n- Ship NotepadRS MVP"
        );
        assert_eq!(restored.documents[0].cursor_char_index, 12);
        assert_eq!(restored.documents[1].content, "fn main() {}\n");
        assert_eq!(restored.documents[1].language, "Rust");
        assert_eq!(
            restored.documents[2].content,
            "# Original\nUpdated in memory!"
        );
        assert!(restored.documents[2].is_dirty);
    }

    #[test]
    fn recent_files_enforces_cap_and_rejects_control_chars() {
        let mut settings = AppSettings::default();
        settings.record_recent_file(PathBuf::from("bad\0path.txt"));
        settings.record_recent_file(PathBuf::from("bad\npath.txt"));
        assert!(settings.recent_files.is_empty());

        for i in 0..(MAX_RECENT_FILES + 5) {
            settings.record_recent_file(PathBuf::from(format!("/tmp/file_{i}.txt")));
        }
        assert_eq!(settings.recent_files.len(), MAX_RECENT_FILES);
        assert_eq!(
            settings.recent_files[0],
            PathBuf::from(format!("/tmp/file_{}.txt", MAX_RECENT_FILES + 4))
        );
    }

    #[test]
    fn rejects_session_backup_path_traversal() {
        let dir = tempdir().unwrap();
        let secret = dir.path().join("secret.txt");
        fs::write(&secret, "TOP_SECRET").unwrap();

        let store = SessionStore::with_root(dir.path().join("session"));
        fs::create_dir_all(store.backups_dir()).unwrap();
        let malicious_session = r#"{
            "active_tab": 0,
            "next_tab_id": 2,
            "next_untitled_number": 2,
            "settings": {},
            "tabs": [{
                "id": 1,
                "title": "loot",
                "path": null,
                "backup_filename": "../../secret.txt",
                "is_dirty": true,
                "line_ending": "Lf",
                "encoding": "Utf8",
                "language": "Plain Text",
                "cursor_char_index": 0
            }]
        }"#;
        fs::write(store.session_file(), malicious_session).unwrap();
        assert!(store.load().is_none());
    }

    #[test]
    fn theme_and_ui_scale_sanitize_and_migrate_cleanly() {
        // Legacy session JSON with only `dark_mode: false` migrates to Light.
        let mut legacy_light: AppSettings =
            serde_json::from_str(r#"{"dark_mode": false}"#).unwrap();
        legacy_light.sanitize();
        assert_eq!(legacy_light.resolved_theme(), AppTheme::Light);
        assert!(!legacy_light.dark_mode);
        assert_eq!(legacy_light.effective_ui_scale(), DEFAULT_UI_SCALE);

        // New themes (PureBlack, AbyssBlue) round-trip and keep dark_mode = true.
        for theme in [AppTheme::PureBlack, AppTheme::AbyssBlue] {
            let mut s = AppSettings::default();
            s.set_theme(theme);
            s.ui_scale = 1.35;
            let json = serde_json::to_string(&s).unwrap();
            let mut parsed: AppSettings = serde_json::from_str(&json).unwrap();
            parsed.sanitize();
            assert_eq!(parsed.resolved_theme(), theme);
            assert!(parsed.dark_mode);
            assert!((parsed.effective_ui_scale() - 1.35).abs() < 1e-6);
        }

        // Out-of-range / NaN UI scale values are clamped safely.
        let mut bad = AppSettings {
            ui_scale: f32::NAN,
            ..Default::default()
        };
        bad.sanitize();
        assert_eq!(bad.ui_scale, DEFAULT_UI_SCALE);

        bad.ui_scale = 99.0;
        bad.sanitize();
        assert_eq!(bad.ui_scale, MAX_UI_SCALE);

        bad.ui_scale = 0.1;
        bad.sanitize();
        assert_eq!(bad.ui_scale, MIN_UI_SCALE);
    }
}
