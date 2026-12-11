//! Fast `.gitignore`-aware project-wide text search (`Cmd+Shift+F`).
//!
//! Uses parallel directory walking (ripgrep's `ignore` crate) and byte-level
//! matching so results can stream to the UI without waiting for a full scan.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use globset::GlobSet;
use ignore::{WalkBuilder, WalkState};

use crate::skip::is_always_skipped_entry_name;

mod filters;
mod pattern;
mod replace;

use filters::compile_patterns;
pub use filters::{SearchFileFilters, SearchPathFilterError};
pub use pattern::{SearchOptions, SearchPattern, SearchPatternError};
pub use replace::{
    ProjectTextReplaceSummary, ReplaceFailure, ReplaceFailureReason, replace_all_in_text,
    replace_project_text,
};

/// Skip files larger than 2 MiB to keep global project search instantaneous.
const MAX_SEARCH_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Number of leading bytes inspected to detect binary files.
const BINARY_PROBE_BYTES: usize = 4096;
/// Maximum preview characters returned per matching line.
const MAX_PREVIEW_CHARS: usize = 120;

/// A single matching line discovered by [`search_project_text`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextSearchHit {
    /// Absolute path to the file containing the match.
    pub full_path: PathBuf,
    /// Forward-slash relative path from the project root.
    pub relative_path: String,
    /// One-based line number of the match.
    pub line_number: usize,
    /// One-based UTF-8 character column of the first match on that line.
    pub column: usize,
    /// Length of the first match on that line, in UTF-8 characters.
    pub match_chars: usize,
    /// Trimmed single-line preview snippet.
    pub line_preview: String,
}

/// Summary of a project-wide search invocation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextSearchResult {
    /// Ordered matching hits up to the requested limit.
    pub hits: Vec<TextSearchHit>,
    /// `true` if more matches existed beyond `max_results`.
    pub truncated: bool,
}

struct SearchRun<'a> {
    root: &'a Path,
    pattern: SearchPattern,
    max_results: usize,
    include: &'a GlobSet,
    exclude: GlobSet,
    respect_gitignore: bool,
}

/// Searches all non-ignored UTF-8 text files under `root` for `query`.
pub fn search_project_text(
    root: &Path,
    query: &str,
    case_sensitive: bool,
    max_results: usize,
) -> TextSearchResult {
    search_text(
        SearchRun {
            root,
            pattern: SearchPattern::literal(query.trim(), case_sensitive),
            max_results,
            include: &GlobSet::empty(),
            exclude: GlobSet::empty(),
            respect_gitignore: true,
        },
        |_| true,
    )
}

/// Searches files matching the include list and none of the exclude list.
///
/// Lists are comma-separated globs. Patterns apply at every depth unless prefixed with `./`.
/// Matching a directory also matches its descendants.
/// A bare extension such as `.md` is shorthand for `*.md`.
/// A line number appended to a literal filename, such as `features.md:23`, is optional.
///
/// # Errors
///
/// Returns the corresponding field error if an include or exclude glob cannot be compiled.
pub fn search_project_text_filtered(
    root: &Path,
    query: &str,
    case_sensitive: bool,
    max_results: usize,
    include: &str,
    exclude: &str,
) -> Result<TextSearchResult, SearchPathFilterError> {
    search_project_text_with_filters(
        root,
        query,
        case_sensitive,
        max_results,
        SearchFileFilters {
            include,
            exclude,
            ..SearchFileFilters::default()
        },
    )
}

/// Searches within the specified file patterns and optionally applies Git ignore rules.
///
/// # Errors
///
/// Returns the corresponding field error if an include or exclude glob cannot be compiled.
pub fn search_project_text_with_filters(
    root: &Path,
    query: &str,
    case_sensitive: bool,
    max_results: usize,
    filters: SearchFileFilters<'_>,
) -> Result<TextSearchResult, SearchPathFilterError> {
    let pattern = SearchPattern::literal(query.trim(), case_sensitive);
    search_project_text_with_progress(root, &pattern, max_results, filters, |_| true)
}

/// Searches for `pattern` like [`search_project_text_with_filters`], but invokes `on_batch` as
/// matches are found.
///
/// `on_batch` may be called from walk worker threads. Return `false` to cancel the search early.
///
/// # Errors
///
/// Returns the corresponding field error if an include or exclude glob cannot be compiled.
pub fn search_project_text_with_progress(
    root: &Path,
    pattern: &SearchPattern,
    max_results: usize,
    filters: SearchFileFilters<'_>,
    on_batch: impl Fn(&[TextSearchHit]) -> bool + Send + Sync + 'static,
) -> Result<TextSearchResult, SearchPathFilterError> {
    let include = compile_patterns(filters.include).map_err(SearchPathFilterError::Include)?;
    let exclude = compile_patterns(filters.exclude).map_err(SearchPathFilterError::Exclude)?;
    Ok(search_text(
        SearchRun {
            root,
            pattern: pattern.clone(),
            max_results,
            include: &include,
            exclude,
            respect_gitignore: filters.respect_gitignore,
        },
        on_batch,
    ))
}

type SearchBatchCallback = Arc<dyn Fn(&[TextSearchHit]) -> bool + Send + Sync>;

struct SearchShared {
    root: Arc<PathBuf>,
    include: Arc<GlobSet>,
    pattern: SearchPattern,
    max_results: usize,
    collected: Arc<Mutex<Vec<TextSearchHit>>>,
    hit_count: Arc<AtomicUsize>,
    truncated: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    on_batch: SearchBatchCallback,
}

fn search_text(
    run: SearchRun<'_>,
    on_batch: impl Fn(&[TextSearchHit]) -> bool + Send + Sync + 'static,
) -> TextSearchResult {
    if run.pattern.is_empty() || !run.root.is_dir() || run.max_results == 0 {
        return TextSearchResult::default();
    }

    let shared = Arc::new(SearchShared {
        root: Arc::new(
            run.root
                .canonicalize()
                .unwrap_or_else(|_| run.root.to_path_buf()),
        ),
        include: Arc::new(run.include.clone()),
        pattern: run.pattern,
        max_results: run.max_results,
        collected: Arc::new(Mutex::new(Vec::new())),
        hit_count: Arc::new(AtomicUsize::new(0)),
        truncated: Arc::new(AtomicBool::new(false)),
        cancelled: Arc::new(AtomicBool::new(false)),
        on_batch: Arc::new(on_batch),
    });

    let walk_root = Arc::clone(&shared.root);
    let exclude_for_filter = Arc::new(run.exclude);
    WalkBuilder::new(shared.root.as_path())
        .hidden(false)
        .require_git(false)
        .ignore(run.respect_gitignore)
        .git_ignore(run.respect_gitignore)
        .git_global(run.respect_gitignore)
        .git_exclude(run.respect_gitignore)
        .max_filesize(Some(MAX_SEARCH_FILE_BYTES))
        .threads(0)
        .filter_entry(move |entry| {
            !is_always_skipped_entry_name(entry.file_name())
                && (exclude_for_filter.is_empty()
                    || entry
                        .path()
                        .strip_prefix(walk_root.as_path())
                        .map_or(true, |path| !exclude_for_filter.is_match(path)))
        })
        .build_parallel()
        .run(|| {
            let shared = Arc::clone(&shared);
            Box::new(move |entry| visit_search_entry(&shared, entry))
        });

    finish_search_result(&shared)
}

fn visit_search_entry(
    shared: &SearchShared,
    entry: Result<ignore::DirEntry, ignore::Error>,
) -> WalkState {
    if shared.cancelled.load(Ordering::Relaxed) {
        return WalkState::Quit;
    }
    if shared.hit_count.load(Ordering::Relaxed) >= shared.max_results {
        return WalkState::Quit;
    }

    let Ok(entry) = entry else {
        return WalkState::Continue;
    };
    if !entry
        .file_type()
        .is_some_and(|file_type| file_type.is_file())
    {
        return WalkState::Continue;
    }

    let path = entry.path();
    let relative = path.strip_prefix(shared.root.as_path()).unwrap_or(path);
    if !shared.include.is_empty()
        && !relative
            .ancestors()
            .any(|path| !path.as_os_str().is_empty() && shared.include.is_match(path))
    {
        return WalkState::Continue;
    }

    let Ok(bytes) = fs::read(path) else {
        return WalkState::Continue;
    };
    if is_likely_binary(&bytes) {
        return WalkState::Continue;
    }

    let remaining = shared
        .max_results
        .saturating_sub(shared.hit_count.load(Ordering::Relaxed));
    if remaining == 0 {
        return WalkState::Quit;
    }

    let relative_path = relative.to_string_lossy().replace('\\', "/");
    // Probe one past the remaining budget so overflow can mark `truncated`.
    let file_hits = search_file_bytes(
        path,
        &relative_path,
        &bytes,
        &shared.pattern,
        remaining.saturating_add(1),
    );
    publish_file_hits(shared, file_hits)
}

fn publish_file_hits(shared: &SearchShared, mut file_hits: Vec<TextSearchHit>) -> WalkState {
    if file_hits.is_empty() {
        return WalkState::Continue;
    }

    let previous = shared.hit_count.load(Ordering::Relaxed);
    if previous >= shared.max_results {
        shared.truncated.store(true, Ordering::Relaxed);
        return WalkState::Quit;
    }

    let keep = shared.max_results.saturating_sub(previous);
    if file_hits.len() > keep {
        shared.truncated.store(true, Ordering::Relaxed);
        file_hits.truncate(keep);
    }
    if file_hits.is_empty() {
        return WalkState::Quit;
    }

    let added = file_hits.len();
    shared.hit_count.fetch_add(added, Ordering::Relaxed);

    if let Ok(mut guard) = shared.collected.lock() {
        guard.extend(file_hits.iter().cloned());
    }
    if !(shared.on_batch)(&file_hits) {
        shared.cancelled.store(true, Ordering::Relaxed);
        return WalkState::Quit;
    }
    if previous + added >= shared.max_results {
        return WalkState::Quit;
    }
    WalkState::Continue
}

fn finish_search_result(shared: &SearchShared) -> TextSearchResult {
    let mut hits = match shared.collected.lock() {
        Ok(guard) => guard.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    };
    if hits.len() > shared.max_results {
        hits.truncate(shared.max_results);
        shared.truncated.store(true, Ordering::Relaxed);
    }

    TextSearchResult {
        hits,
        truncated: shared.truncated.load(Ordering::Relaxed),
    }
}

fn search_file_bytes(
    path: &Path,
    relative_path: &str,
    bytes: &[u8],
    pattern: &SearchPattern,
    max_hits: usize,
) -> Vec<TextSearchHit> {
    let mut hits = Vec::new();
    if max_hits == 0 || pattern.is_empty() {
        return hits;
    }

    let mut line_start = 0usize;
    let mut line_number = 1usize;

    while line_start <= bytes.len() {
        let rest = bytes.get(line_start..).unwrap_or(&[]);
        let line_end_rel = memchr::memchr(b'\n', rest);
        let raw_end = line_end_rel.map_or(bytes.len(), |offset| line_start + offset);
        let mut line_end = raw_end;
        if line_end > line_start && bytes.get(line_end - 1) == Some(&b'\r') {
            line_end -= 1;
        }
        let line = bytes.get(line_start..line_end).unwrap_or(&[]);

        if let Some(found) = pattern.find_in_line(line, 0) {
            hits.push(TextSearchHit {
                full_path: path.to_path_buf(),
                relative_path: relative_path.to_owned(),
                line_number,
                column: utf8_column(line, found.start),
                match_chars: utf8_len(line.get(found).unwrap_or(&[])),
                line_preview: make_preview_from_bytes(line),
            });
            if hits.len() >= max_hits {
                break;
            }
        }

        if line_end_rel.is_none() {
            break;
        }
        line_start = raw_end + 1;
        line_number += 1;
    }

    hits
}

fn utf8_column(line: &[u8], byte_idx: usize) -> usize {
    utf8_len(line.get(..byte_idx).unwrap_or(&[])) + 1
}

fn utf8_len(bytes: &[u8]) -> usize {
    String::from_utf8_lossy(bytes).chars().count()
}

fn is_likely_binary(bytes: &[u8]) -> bool {
    let probe_len = bytes.len().min(BINARY_PROBE_BYTES);
    bytes
        .get(..probe_len)
        .is_some_and(|slice| slice.contains(&0))
}

fn make_preview_from_bytes(line: &[u8]) -> String {
    let text = String::from_utf8_lossy(line);
    let trimmed = text.trim();
    let mut preview: String = trimmed.chars().take(MAX_PREVIEW_CHARS).collect();
    if trimmed.chars().count() > MAX_PREVIEW_CHARS {
        preview.push('…');
    }
    preview
}

#[cfg(test)]
mod tests;
