//! Walks a project in parallel and streams the markers of each file.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use ignore::{WalkBuilder, WalkState};

use super::{MarkerHit, MarkerSet, MarkerSyntax, scan_text_markers};
use crate::content_search::{MAX_SEARCH_FILE_BYTES, is_likely_binary};
use crate::skip::is_always_skipped_entry_name;
use crate::unreadable::UnreadableCount;
use crate::walk_threads::walk_threads;

/// How a marker search ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MarkerSearchSummary {
    /// More markers existed than `max_results`.
    pub truncated: bool,
    /// `cancel` was set or `on_batch` returned `false` before the walk finished.
    pub cancelled: bool,
    /// Files and folders that could not be read, so their markers are missing.
    pub unreadable: usize,
}

struct Shared {
    root: PathBuf,
    markers: MarkerSet,
    max_results: usize,
    found: AtomicUsize,
    truncated: AtomicBool,
    stopped: AtomicBool,
    unreadable: UnreadableCount,
    cancel: Arc<AtomicBool>,
}

/// Finds the markers of every text file under `root`.
///
/// Calls `on_batch` with the markers of one file at a time (in line order) from walk worker
/// threads. Files ignored by `.gitignore` and
/// other ignore files are skipped when `respect_gitignore` is set; always-skipped folders
/// (`.git`, `node_modules`, …), binary files, and files over 2 MiB always are.
///
/// Stops early when `cancel` is set, when `on_batch` returns `false`, or after `max_results`
/// markers.
pub fn search_project_markers(
    root: &Path,
    markers: &MarkerSet,
    respect_gitignore: bool,
    max_results: usize,
    cancel: Arc<AtomicBool>,
    on_batch: impl Fn(Vec<MarkerHit>) -> bool + Send + Sync,
) -> MarkerSearchSummary {
    if markers.is_empty() || max_results == 0 || !root.is_dir() {
        return MarkerSearchSummary::default();
    }
    let shared = Shared {
        root: root.canonicalize().unwrap_or_else(|_| root.to_path_buf()),
        markers: markers.clone(),
        max_results,
        found: AtomicUsize::new(0),
        truncated: AtomicBool::new(false),
        stopped: AtomicBool::new(false),
        unreadable: UnreadableCount::default(),
        cancel,
    };
    WalkBuilder::new(&shared.root)
        .hidden(false)
        .require_git(false)
        .ignore(respect_gitignore)
        .git_ignore(respect_gitignore)
        .git_global(respect_gitignore)
        .git_exclude(respect_gitignore)
        .max_filesize(Some(MAX_SEARCH_FILE_BYTES))
        .threads(walk_threads())
        .filter_entry(|entry| !is_always_skipped_entry_name(entry.file_name()))
        .build_parallel()
        .run(|| Box::new(|entry| visit(&shared, &on_batch, entry)));
    MarkerSearchSummary {
        truncated: shared.truncated.load(Ordering::Relaxed),
        cancelled: shared.stopped.load(Ordering::Relaxed) || shared.cancel.load(Ordering::Relaxed),
        unreadable: shared.unreadable.get(),
    }
}

fn visit(
    shared: &Shared,
    on_batch: &(impl Fn(Vec<MarkerHit>) -> bool + Send + Sync),
    entry: Result<ignore::DirEntry, ignore::Error>,
) -> WalkState {
    if shared.cancel.load(Ordering::Relaxed)
        || shared.stopped.load(Ordering::Relaxed)
        || shared.truncated.load(Ordering::Relaxed)
    {
        return WalkState::Quit;
    }
    let entry = match entry {
        Ok(entry) => entry,
        Err(err) => {
            shared.unreadable.note_walk(&err);
            return WalkState::Continue;
        }
    };
    if !entry.file_type().is_some_and(|kind| kind.is_file()) {
        return WalkState::Continue;
    }
    let path = entry.path();
    let Some(syntax) = MarkerSyntax::for_path(path) else {
        return WalkState::Continue;
    };
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) => {
            shared.unreadable.note(path, &err);
            return WalkState::Continue;
        }
    };
    if is_likely_binary(&bytes) {
        return WalkState::Continue;
    }
    let relative = path.strip_prefix(&shared.root).unwrap_or(path);
    let relative_path = relative.to_string_lossy().replace('\\', "/");
    let mut hits = Vec::new();
    scan_text_markers(&bytes, syntax, &shared.markers, |found| {
        hits.push(MarkerHit {
            full_path: path.to_path_buf(),
            relative_path: relative_path.clone(),
            line_number: found.line_number,
            column: found.column,
            marker: found.marker,
            message: found.message,
        });
        true
    });
    publish(shared, on_batch, hits)
}

fn publish(
    shared: &Shared,
    on_batch: &(impl Fn(Vec<MarkerHit>) -> bool + Send + Sync),
    mut hits: Vec<MarkerHit>,
) -> WalkState {
    if hits.is_empty() {
        return WalkState::Continue;
    }
    let before = shared.found.fetch_add(hits.len(), Ordering::Relaxed);
    let room = shared.max_results.saturating_sub(before);
    if hits.len() > room {
        hits.truncate(room);
        shared.truncated.store(true, Ordering::Relaxed);
    }
    if !hits.is_empty() && !on_batch(hits) {
        shared.stopped.store(true, Ordering::Relaxed);
    }
    if shared.truncated.load(Ordering::Relaxed) || shared.stopped.load(Ordering::Relaxed) {
        WalkState::Quit
    } else {
        WalkState::Continue
    }
}
