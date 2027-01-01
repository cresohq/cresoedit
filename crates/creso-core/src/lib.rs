//! Core domain types and pure Rust editor logic for CresoEdit.
//!
//! This crate is intentionally free of any UI or rendering dependencies so all
//! editor logic remains fast, modular, and exhaustively unit-testable.

pub mod agent_delegation;
pub mod agent_settings;
pub mod ai_workspace;
pub mod app_icon;
pub mod bracket_depth;
pub mod bug_report;
pub mod chat_tips;
pub mod child_env;
pub mod clock;
pub mod comment;
pub mod comment_spans;
pub mod completion;
pub mod config;
mod config_share;
pub use config_share::toml_string;
mod display_loss;
pub mod document;
pub mod editor_session;
pub mod encoding;
pub mod file_kind;
pub mod file_uri;
pub mod folder_move;
pub mod font;
pub mod formatter;
pub mod git_settings;
pub mod hash;
pub mod icon_pack;
pub mod image_decode;
pub mod image_size;
pub mod indent_detect;
pub mod keep_awake;
pub mod language;
pub mod language_addons;
pub mod large_file;
pub mod launch;
pub mod layout;
pub mod lenient;
pub mod logging;
pub mod machine;
pub mod paths;
pub mod private_file;
#[cfg(windows)]
pub mod process_tree;
pub mod prompt_skills;
pub mod remote_settings;
pub mod search_path;
pub mod sharing;
#[cfg(target_os = "linux")]
pub mod system_notice;
pub mod text;
pub mod theme;
pub mod thinking;
mod toml_text;
pub mod tool_install;
#[cfg(any(windows, test))]
pub mod windows_user;
pub use folder_move::{FolderMove, move_stored_data};
pub use font::resolve_mono_font;
pub mod line_ops;
pub mod line_range;
pub mod local_history_settings;
pub mod merge_conflict;
pub mod nav_history;
pub mod session;
mod settings_lock;
pub mod snippets;
pub mod sticky_scroll;
pub mod tabs;
pub mod unsaved;
pub mod urls;
pub mod user_mcp;
pub mod workspace_profiles;

pub use bracket_depth::{BracketDepthCache, BracketToken};
pub use comment::{CommentSyntax, comment_syntax_for_language, toggle_line_comment};
pub use completion::{
    CompletionDismissAction, CompletionDismissState, MAX_BUFFER_COMPLETIONS, MIN_AUTO_PREFIX_CHARS,
    MIN_INVOKED_PREFIX_CHARS, identifier_prefix, is_word_char, iter_words, suggest_buffer_words,
};
pub use config::{
    AppConfig, AutosaveTiming, ClockFormat, ConfigChange, ConfigFileSync, ConfigNotice,
    DEFAULT_AGENT_DOCK_WIDTH, DEFAULT_AGENT_TOOLTIP_TITLE_CHARS, DEFAULT_FONT_SIZE,
    DEFAULT_MINIMAP_WIDTH, DEFAULT_SIDEBAR_WIDTH, DEFAULT_TERMINAL_HEIGHT, DEFAULT_UI_SCALE,
    DEFAULT_VOICE_SPEED, DiskCheck, FileDisplay, FindMode, GitProfile, ImageToolbarPosition,
    KeyOverrides, KeymapPreset, LoadedConfig, LogLevel, MAX_AGENT_DOCK_WIDTH,
    MAX_AGENT_TOOLTIP_TITLE_CHARS, MAX_FONT_SIZE, MAX_MINIMAP_WIDTH, MAX_SIDEBAR_WIDTH,
    MAX_TERMINAL_HEIGHT, MAX_UI_SCALE, MAX_VOICE_SPEED, MIN_AGENT_DOCK_WIDTH,
    MIN_AGENT_TOOLTIP_TITLE_CHARS, MIN_FONT_SIZE, MIN_MINIMAP_WIDTH, MIN_SIDEBAR_WIDTH,
    MIN_TERMINAL_HEIGHT, MIN_UI_SCALE, MIN_VOICE_SPEED, SCHEMA_VERSION, SidebarPosition,
    StatusBarItems, UI_SCALE_STEP, WriteOutcome, edit_agent_delegation, merge_three_way,
    turn_remote_access,
};
pub use display_loss::{note_display_lost, take_display_lost};
pub use document::{
    ATOMIC_SAVE_TEMP_MARKER, DiskStamp, Document, DocumentId, DocumentTextSnapshot, FileCopy,
    LineEnding, ReadOnlyPolicy, ReloadSpec, atomic_create_with, atomic_write, atomic_write_with,
    atomic_write_with_policy, copy_file_contents, ensure_unchanged_on_disk, rope_contains_cr,
};
pub use editor_session::{EditorSession, FileView, LayoutNode, SavedAxis};
pub use encoding::{
    DecodeError, DecodedText, ENCODING_CHOICES, OpenEncoding, TextEncoding, UnrepresentableChar,
};
pub use file_kind::FileKind;
pub use file_uri::{file_uri_path, percent_decode_bytes};
pub use git_settings::{GitSettings, PostCommitCommand, ROOT_REPO_KEY, WorkspaceGitPanelState};
pub use image_decode::decode_image;
pub use image_size::{PixelSize, format_image_size_label, read_pixel_size};
pub use indent_detect::{detect_indent_width, detect_rope_indent_width};
pub use language::{ALL_LANGUAGES, LanguageId};
pub use large_file::{
    MAX_COLOR_PREVIEW_BYTES, MAX_COMPLETION_ACTIVE_BYTES, MAX_COMPLETION_TAB_BYTES,
    MAX_CONFLICT_SCAN_BYTES, MAX_GUTTER_DIFF_BYTES, MAX_SELECTION_OCCURRENCE_BYTES,
    MAX_SELECTION_OCCURRENCES, MAX_SYMBOL_NAVIGATION_BYTES, MAX_SYNTAX_HIGHLIGHT_BYTES,
    MAX_SYNTAX_HIGHLIGHT_LINE_BYTES, MAX_URL_DECORATIONS, MAX_URL_SCAN_BYTES,
    exceeds_syntax_highlight_limits, rope_allows_syntax_highlighting,
    rope_exceeds_syntax_highlight_limits,
};
pub use launch::{LaunchActivation, LaunchRequest};
pub use layout::{
    DEFAULT_SPLIT_RATIO, DropZone, EditorPane, MAX_SPLIT_RATIO, MIN_SPLIT_RATIO, PaneId, SplitAxis,
    SplitNode, SplitTree, detect_drop_zone,
};
pub use line_ops::{
    CutLineResult, MoveDirection, MoveLinesResult, TextEdit, compute_minimal_edit, copy_line,
    cut_line, duplicate_lines, move_lines,
};
pub use line_range::{
    LineRangeEdit, cut_line_in_rope, duplicate_lines_in_rope, move_lines_in_rope,
    toggle_line_comment_in_rope,
};
pub use local_history_settings::{LocalHistorySettings, format_disk_size};
pub use paths::{
    addons_dir, app_cache_dir, app_data_dir, app_state_dir, app_support_dir, crash_last_path,
    downloads_dir, ensure_logs_dir, logs_dir, pilot_dir, remote_devices_path, runtime_dir,
    session_path, take_pending_crash_notice, write_crash_report,
};
pub use remote_settings::{
    DEFAULT_REMOTE_PORT, MIN_REMOTE_PORT, RemoteAccessConfig, RemoteBindMode, SMART_RELAY,
    canonicalize_project_path,
};
pub use ropey::Rope;
pub use session::{
    AppSession, DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH,
    SCHEMA_VERSION as SESSION_SCHEMA_VERSION, WindowGeometry, WindowMode, WindowSession,
    WindowView,
};
pub use settings_lock::with_settings_lock;
pub use tabs::{ClosedTabEntry, OpenOutcome, TabManager};
pub use unsaved::{
    BufferBackup, MAX_SLOT_AGE, RestoredBuffer, RestoredDocument, SlotId, SlotSummary, UnsavedStore,
};
pub use urls::{DetectedUrl, find_urls, find_urls_capped, url_at_offset_in_line};

use thiserror::Error;

/// Canonical application name displayed across window chrome and metadata.
pub const APP_NAME: &str = "CresoEdit";

/// Crate-level version string derived from Cargo metadata.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Immutable metadata describing the running CresoEdit instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppMetadata {
    name: &'static str,
    version: &'static str,
}

impl AppMetadata {
    /// Returns the default compile-time metadata for CresoEdit.
    pub const fn current() -> Self {
        Self {
            name: APP_NAME,
            version: APP_VERSION,
        }
    }

    /// Returns the human-readable application name.
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// Returns the semantic application version.
    pub const fn version(&self) -> &'static str {
        self.version
    }

    /// Formats a window title for an optional active context (e.g., project or file).
    pub fn window_title(&self, context: Option<&str>) -> String {
        match context {
            Some(ctx) if !ctx.trim().is_empty() => format!("{ctx} — {}", self.name),
            _ => self.name.to_owned(),
        }
    }
}

impl Default for AppMetadata {
    fn default() -> Self {
        Self::current()
    }
}

/// Top-level domain error type for `creso-core`.
#[derive(Debug, Error)]
pub enum CoreError {
    /// An underlying I/O operation failed.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// The file to save is not writable (permissions, ACL, or a locked file); nothing was
    /// written. Saving again with [`ReadOnlyPolicy::Overwrite`] replaces it anyway.
    #[error("{} is read-only", creso_ssh::path::plain(path))]
    ReadOnly {
        /// The file the save was aimed at.
        path: std::path::PathBuf,
    },
    /// The file to save is locked against any change (locked in Finder, an immutable flag, or
    /// on Windows held open by another program); nothing was written.
    #[error("{} is locked", creso_ssh::path::plain(path))]
    Locked {
        /// The file the save was aimed at.
        path: std::path::PathBuf,
    },
    /// A save went through a symlink whose target does not exist; nothing was written.
    #[error(
        "{} is a symlink to a file that does not exist",
        creso_ssh::path::plain(link)
    )]
    DanglingSymlink {
        /// The symlink the save was aimed at.
        link: std::path::PathBuf,
        /// Why the link could not be resolved.
        source: std::io::Error,
    },
    /// The file changed on disk since the editor last read or wrote it; nothing was written.
    #[error("{} changed on disk", creso_ssh::path::plain(path))]
    ChangedOnDisk {
        /// The file the save was aimed at.
        path: std::path::PathBuf,
    },
    /// Failed to serialize configuration TOML.
    #[error("config serialization error: {0}")]
    ConfigSerialize(#[from] toml::ser::Error),
    /// Failed to parse configuration TOML.
    #[error("config parse error: {0}")]
    ConfigDeserialize(#[from] toml::de::Error),
    /// A file's bytes could not be opened as text (binary, or invalid in the chosen encoding).
    #[error("{0}")]
    Decode(#[from] DecodeError),
    /// The save encoding cannot represent a character of the text; nothing was written.
    #[error("{0}")]
    Unrepresentable(#[from] UnrepresentableChar),
    /// Persistent file uses an unsupported `schema_version`.
    #[error("unsupported schema_version {found} (expected {expected})")]
    UnsupportedSchema {
        /// Version found in the file.
        found: u32,
        /// Version this build understands.
        expected: u32,
    },
}

impl CoreError {
    /// The error as an [`std::io::Error`] for callers that report I/O errors: an
    /// [`CoreError::Io`] is returned unchanged (keeping its kind), anything else is wrapped.
    #[must_use]
    pub fn into_io_error(self) -> std::io::Error {
        match self {
            Self::Io(err) => err,
            other => std::io::Error::other(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{APP_NAME, AppMetadata, CoreError};

    #[test]
    fn current_metadata_matches_app_name() {
        let meta = AppMetadata::current();
        assert_eq!(meta.name(), APP_NAME);
        assert_ne!(meta.version(), "");
    }

    #[test]
    fn io_errors_keep_their_kind_and_others_their_message() {
        let io = CoreError::Io(std::io::Error::from(std::io::ErrorKind::AlreadyExists));
        assert_eq!(io.into_io_error().kind(), std::io::ErrorKind::AlreadyExists);
        let locked = CoreError::Locked {
            path: "a.txt".into(),
        };
        assert_eq!(locked.into_io_error().to_string(), "a.txt is locked");
    }

    #[cfg(windows)]
    #[test]
    fn save_errors_show_windows_paths_without_the_verbatim_prefix() {
        let locked = CoreError::Locked {
            path: r"\\?\C:\Projekt Ü\a.txt".into(),
        };
        assert_eq!(locked.to_string(), r"C:\Projekt Ü\a.txt is locked");
    }

    #[test]
    fn window_title_without_context_uses_app_name() {
        let meta = AppMetadata::current();
        assert_eq!(meta.window_title(None), APP_NAME);
        assert_eq!(meta.window_title(Some("   ")), APP_NAME);
    }

    #[test]
    fn window_title_with_context_formats_cleanly() {
        let meta = AppMetadata::current();
        assert_eq!(
            meta.window_title(Some("cresoedit")),
            format!("cresoedit — {APP_NAME}")
        );
    }
}
