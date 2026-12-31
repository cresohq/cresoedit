//! Pure Rust project management, file tree indexing, Quick Open fuzzy search, full-text search,
//! and live watching.
//!
//! Zero UI dependencies: all logic here runs off the GPUI UI thread and is unit-tested directly.

pub mod content_search;
pub mod disk_probe;
pub mod editorconfig;
pub mod environments;
pub mod error;
pub mod markers;
pub mod mention;
#[cfg(target_os = "linux")]
mod sandbox_placeholders;
pub mod search;
pub mod skip;
pub mod store;
pub mod symbols;
pub mod tasks;
pub mod tree;
mod unreadable;
mod walk_threads;
pub mod watcher;

pub use content_search::{
    ProjectTextReplaceSummary, ReplaceFailure, ReplaceFailureReason, SearchFileFilters,
    SearchOptions, SearchPathFilterError, SearchPattern, SearchPatternError, TextSearchHit,
    TextSearchResult, replace_project_text, scoped_replace_paths,
    search_project_text_with_progress,
};
pub use creso_core::ATOMIC_SAVE_TEMP_MARKER;
pub use disk_probe::{PathStampProbe, open_paths_outside_root, outside_root_paths_match};
pub use error::{ProjectError, SnapshotLimit};
pub use markers::{
    MarkerHit, MarkerQuery, MarkerSearchSummary, MarkerSet, filter_marker_hits, relocate_marker,
    search_project_markers,
};
pub use mention::{MentionKind, MentionMatch, MentionSources, project_folders, rank_mentions};
pub use search::{QuickOpenMatch, fuzzy_search_files};
pub use skip::{
    is_always_skipped_dir_name, is_always_skipped_entry_name, is_atomic_save_temp_name,
    path_has_always_skipped_component,
};
pub use store::{ProjectEntry, ProjectSearchSession, ProjectSession, ProjectStore};
pub use symbols::{
    CursorToken, DefinitionTarget, MAX_SYMBOL_COMPLETION_NAMES, MAX_SYMBOL_COMPLETION_SCAN,
    PackSymbol, PackSymbolQuery, SymbolCompletion, SymbolDef, SymbolIndex, SymbolKind,
    active_symbols_at_line, extract_file_symbols, is_symbol_indexable_language,
    set_pack_symbol_query,
};
pub use tasks::{ProjectTask, TaskDraft, TaskError};
pub use tree::{
    CompactSegment, DEFAULT_MAX_INDEX_ENTRIES, ExplorerEntry, ExplorerListing, ExplorerRows,
    ExplorerTree, FlatTreeRow, FsSnapshot, LinkKind, ProjectFile, capture_entry, check_rename,
    create_directory, create_file, delete_entries_with_snapshots, delete_entry, duplicate_entry,
    entry_exists, import_bytes_into_dir, import_entry_into_dir, lists_all_files, move_entry_exact,
    move_entry_into_dir, read_explorer_directory, relative_display_path, rename_entry,
    restore_snapshot, scan_project_files, snapshot_entry,
};
pub use watcher::{ChangeFeed, ChangedPaths, ExplorerChanges, FeedBatch, ProjectWatcher};
