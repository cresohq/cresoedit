use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use creso_core::{CoreError, atomic_write};
use globset::GlobSet;
use ignore::{WalkBuilder, WalkState};

use super::pattern::{SearchPattern, ascii_find_ignore_case};
use super::{
    MAX_SEARCH_FILE_BYTES, SearchFileFilters, SearchPathFilterError, filters::compile_patterns,
    is_likely_binary,
};
use crate::skip::is_always_skipped_entry_name;

/// Counts and applies a literal project-search replacement inside one buffer.
///
/// Case folding matches [`super::search_project_text`]: ASCII-only when `case_sensitive` is false.
#[must_use]
pub fn replace_all_in_text(
    text: &str,
    query: &str,
    replacement: &str,
    case_sensitive: bool,
) -> (String, usize) {
    replace_literal(text, query.trim(), replacement, case_sensitive)
}

/// [`replace_all_in_text`] without trimming `query`.
pub(super) fn replace_literal(
    text: &str,
    query: &str,
    replacement: &str,
    case_sensitive: bool,
) -> (String, usize) {
    if query.is_empty() {
        return (text.to_owned(), 0);
    }
    if case_sensitive {
        if !text.contains(query) {
            return (text.to_owned(), 0);
        }
        let count = text.matches(query).count();
        return (text.replace(query, replacement), count);
    }

    let haystack = text.as_bytes();
    let needle = query.as_bytes();
    let mut out = Vec::with_capacity(haystack.len());
    let mut cursor = 0usize;
    let mut count = 0usize;
    while cursor < haystack.len() {
        let rest = haystack.get(cursor..).unwrap_or(&[]);
        let Some(rel) = ascii_find_ignore_case(rest, needle) else {
            out.extend_from_slice(rest);
            break;
        };
        out.extend_from_slice(haystack.get(cursor..cursor + rel).unwrap_or(&[]));
        out.extend_from_slice(replacement.as_bytes());
        cursor = cursor.saturating_add(rel).saturating_add(needle.len());
        count += 1;
    }
    let replaced = match String::from_utf8(out) {
        Ok(value) => value,
        Err(err) => String::from_utf8_lossy(err.as_bytes()).into_owned(),
    };
    (replaced, count)
}

/// Summary of a project-wide Replace All on disk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectTextReplaceSummary {
    /// Files whose contents changed on disk.
    pub files_changed: usize,
    /// Total replacements written.
    pub replacements: usize,
    /// Files with matches that could not be written, sorted by relative path.
    ///
    /// Files skipped on purpose (binary, not UTF-8, filtered out, open in an editor) are not
    /// listed here.
    pub failed: Vec<ReplaceFailure>,
}

/// A file with matches that Replace All could not change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceFailure {
    /// Absolute path of the file.
    pub full_path: PathBuf,
    /// Path relative to the project root, with `/` separators (like search hits).
    pub relative_path: String,
    /// Why the file was not changed.
    pub reason: ReplaceFailureReason,
}

/// Why Replace All could not change a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplaceFailureReason {
    /// The file is marked read-only; Replace All leaves it untouched.
    ReadOnly,
    /// The file or its folder may not be written.
    PermissionDenied,
    /// The file was removed while Replace All ran.
    Missing,
    /// Any other write error, with the system's message.
    Other(String),
}

impl ReplaceFailureReason {
    fn from_write_error(err: &CoreError) -> Self {
        match err {
            CoreError::Io(io) => Self::from_io(io),
            other => Self::Other(other.to_string()),
        }
    }

    fn from_io(err: &std::io::Error) -> Self {
        match err.kind() {
            ErrorKind::PermissionDenied => Self::PermissionDenied,
            ErrorKind::NotFound => Self::Missing,
            ErrorKind::ReadOnlyFilesystem => Self::ReadOnly,
            _ => Self::Other(err.to_string()),
        }
    }
}

impl fmt::Display for ReplaceFailureReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadOnly => f.write_str("read-only"),
            Self::PermissionDenied => f.write_str("permission denied"),
            Self::Missing => f.write_str("file no longer exists"),
            Self::Other(message) => f.write_str(message),
        }
    }
}

/// Replaces every match of `pattern` under `root`, skipping `skip_paths`.
///
/// Regex patterns expand capture groups in `replacement` (see [`SearchPattern::replace_all`]).
///
/// Paths in `skip_paths` should be absolute (canonical when possible); open editor
/// buffers are expected to be updated by the caller instead.
///
/// # Errors
///
/// Returns the corresponding field error if an include or exclude glob cannot be compiled.
pub fn replace_project_text<S: ::std::hash::BuildHasher>(
    root: &Path,
    pattern: &SearchPattern,
    replacement: &str,
    filters: SearchFileFilters<'_>,
    skip_paths: &HashSet<PathBuf, S>,
) -> Result<ProjectTextReplaceSummary, SearchPathFilterError> {
    let include = compile_patterns(filters.include).map_err(SearchPathFilterError::Include)?;
    let exclude = compile_patterns(filters.exclude).map_err(SearchPathFilterError::Exclude)?;
    if pattern.is_empty() || !root.is_dir() {
        return Ok(ProjectTextReplaceSummary::default());
    }

    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let skip: HashSet<PathBuf> = skip_paths
        .iter()
        .map(|path| path.canonicalize().unwrap_or_else(|_| path.clone()))
        .collect();

    let shared = Arc::new(ReplaceShared {
        root: Arc::new(root),
        include: Arc::new(include),
        pattern: pattern.clone(),
        replacement: replacement.to_owned(),
        skip: Arc::new(skip),
        files_changed: AtomicUsize::new(0),
        replacements: AtomicUsize::new(0),
        failed: Mutex::new(Vec::new()),
    });
    let exclude_for_filter = Arc::new(exclude);
    let walk_root = Arc::clone(&shared.root);

    WalkBuilder::new(shared.root.as_path())
        .hidden(false)
        .require_git(false)
        .ignore(filters.respect_gitignore)
        .git_ignore(filters.respect_gitignore)
        .git_global(filters.respect_gitignore)
        .git_exclude(filters.respect_gitignore)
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
            Box::new(move |entry| visit_replace_entry(&shared, entry))
        });

    let mut failed =
        std::mem::take(&mut *shared.failed.lock().unwrap_or_else(PoisonError::into_inner));
    failed.sort_unstable_by(|a, b| a.relative_path.cmp(&b.relative_path));
    Ok(ProjectTextReplaceSummary {
        files_changed: shared.files_changed.load(Ordering::Relaxed),
        replacements: shared.replacements.load(Ordering::Relaxed),
        failed,
    })
}

struct ReplaceShared {
    root: Arc<PathBuf>,
    include: Arc<GlobSet>,
    pattern: SearchPattern,
    replacement: String,
    skip: Arc<HashSet<PathBuf>>,
    files_changed: AtomicUsize,
    replacements: AtomicUsize,
    failed: Mutex<Vec<ReplaceFailure>>,
}

impl ReplaceShared {
    fn record_failure(&self, path: &Path, relative: &Path, reason: ReplaceFailureReason) {
        self.failed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(ReplaceFailure {
                full_path: path.to_path_buf(),
                relative_path: relative.to_string_lossy().replace('\\', "/"),
                reason,
            });
    }
}

fn visit_replace_entry(
    shared: &ReplaceShared,
    entry: Result<ignore::DirEntry, ignore::Error>,
) -> WalkState {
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
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if shared.skip.contains(&canonical) {
        return WalkState::Continue;
    }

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
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return WalkState::Continue;
    };

    let (replaced, count) = shared.pattern.replace_all(text, &shared.replacement);
    if count == 0 || replaced == text {
        return WalkState::Continue;
    }
    match fs::metadata(path) {
        Ok(meta) if meta.permissions().readonly() => {
            shared.record_failure(path, relative, ReplaceFailureReason::ReadOnly);
            return WalkState::Continue;
        }
        Ok(_) => {}
        Err(err) => {
            shared.record_failure(path, relative, ReplaceFailureReason::from_io(&err));
            return WalkState::Continue;
        }
    }
    if let Err(err) = atomic_write(path, replaced.as_bytes()) {
        shared.record_failure(path, relative, ReplaceFailureReason::from_write_error(&err));
        return WalkState::Continue;
    }
    shared.files_changed.fetch_add(1, Ordering::Relaxed);
    shared.replacements.fetch_add(count, Ordering::Relaxed);
    WalkState::Continue
}
