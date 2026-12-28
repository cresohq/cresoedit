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
    is_likely_binary, search_file_bytes,
};
use crate::skip::is_always_skipped_entry_name;
use crate::walk_threads::walk_threads;

/// Counts and applies a literal project-search replacement inside one buffer.
///
/// Case folding is ASCII-only when `case_sensitive` is false, like the search itself.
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
    /// Files that could not be read, and files with matches that could not be changed, sorted by
    /// relative path.
    ///
    /// Files skipped on purpose (binary, filtered out, open in an editor) are not listed here.
    pub failed: Vec<ReplaceFailure>,
}

/// A file that Replace All could not read or change.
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
    /// The file has matches but is not UTF-8 text, so writing it could damage it.
    NotUtf8,
    /// Any other error, with the system's message.
    Other(String),
}

impl ReplaceFailureReason {
    fn from_write_error(err: &CoreError) -> Self {
        match err {
            CoreError::Io(io) => Self::from_io(io),
            CoreError::ReadOnly { .. } | CoreError::Locked { .. } => Self::ReadOnly,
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
            Self::NotUtf8 => f.write_str("not UTF-8 text"),
            Self::Other(message) => f.write_str(message),
        }
    }
}

fn replace_walk(
    root: &Path,
    respect: bool,
    exclude: GlobSet,
    candidates: Option<HashSet<PathBuf>>,
) -> WalkBuilder {
    let mut walk = WalkBuilder::new(root);
    let root = root.to_path_buf();
    walk.hidden(false)
        .require_git(false)
        .ignore(respect)
        .git_ignore(respect)
        .git_global(respect)
        .git_exclude(respect)
        .max_filesize(Some(MAX_SEARCH_FILE_BYTES))
        .threads(walk_threads())
        .filter_entry(move |entry| {
            candidates
                .as_ref()
                .is_none_or(|paths| paths.contains(entry.path()))
                && !is_always_skipped_entry_name(entry.file_name())
                && (exclude.is_empty()
                    || entry
                        .path()
                        .strip_prefix(&root)
                        .map_or(true, |path| !exclude.is_match(path)))
        });
    walk
}

fn included(relative: &Path, include: &GlobSet) -> bool {
    include.is_empty()
        || relative
            .ancestors()
            .any(|path| !path.as_os_str().is_empty() && include.is_match(path))
}

/// Open paths reached by the disk pass, pruning unrelated directories.
///
/// # Errors
/// Returns an error for invalid include or exclude patterns.
pub fn scoped_replace_paths(
    root: &Path,
    filters: SearchFileFilters<'_>,
    paths: Vec<PathBuf>,
) -> Result<HashSet<PathBuf>, SearchPathFilterError> {
    let include = compile_patterns(filters.include).map_err(SearchPathFilterError::Include)?;
    let exclude = compile_patterns(filters.exclude).map_err(SearchPathFilterError::Exclude)?;
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let pairs: Vec<_> = paths
        .into_iter()
        .filter_map(|path| {
            let canonical = path.canonicalize().ok()?;
            canonical.starts_with(&root).then_some((path, canonical))
        })
        .collect();
    if pairs.is_empty() {
        return Ok(HashSet::new());
    }
    let candidates = pairs
        .iter()
        .flat_map(|(_, path)| path.ancestors().map(Path::to_path_buf))
        .collect();
    let reached: HashSet<_> =
        replace_walk(&root, filters.respect_gitignore, exclude, Some(candidates))
            .build()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry.file_type().is_some_and(|ty| ty.is_file())
                    && entry
                        .path()
                        .strip_prefix(&root)
                        .is_ok_and(|rel| included(rel, &include))
            })
            .map(ignore::DirEntry::into_path)
            .collect();
    Ok(pairs
        .into_iter()
        .filter_map(|(path, canonical)| reached.contains(&canonical).then_some(path))
        .collect())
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
    replace_walk(&shared.root, filters.respect_gitignore, exclude, None)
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
    /// Records a folder the walk could not list.
    fn record_unreadable_folder(&self, err: &ignore::Error) {
        let Some(io) = err.io_error() else {
            return;
        };
        if io.kind() == ErrorKind::NotFound {
            return;
        }
        let path = walk_error_path(err).unwrap_or(&self.root);
        let relative = path.strip_prefix(self.root.as_path()).unwrap_or(path);
        self.record_failure(path, relative, ReplaceFailureReason::from_io(io));
    }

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

/// The file or folder a walk error is about.
fn walk_error_path(err: &ignore::Error) -> Option<&Path> {
    match err {
        ignore::Error::WithPath { path, .. } => Some(path),
        ignore::Error::WithDepth { err, .. } | ignore::Error::WithLineNumber { err, .. } => {
            walk_error_path(err)
        }
        _ => None,
    }
}

fn visit_replace_entry(
    shared: &ReplaceShared,
    entry: Result<ignore::DirEntry, ignore::Error>,
) -> WalkState {
    let entry = match entry {
        Ok(entry) => entry,
        Err(err) => {
            shared.record_unreadable_folder(&err);
            return WalkState::Continue;
        }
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
    if !included(relative, &shared.include) {
        return WalkState::Continue;
    }

    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        // Removed while Replace All ran: nothing is left to change.
        Err(err) if err.kind() == ErrorKind::NotFound => return WalkState::Continue,
        Err(err) => {
            shared.record_failure(path, relative, ReplaceFailureReason::from_io(&err));
            return WalkState::Continue;
        }
    };
    if is_likely_binary(&bytes) {
        return WalkState::Continue;
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        // Project Search lists the matches of these files too.
        if !search_file_bytes(path, "", &bytes, &shared.pattern, 1).is_empty() {
            shared.record_failure(path, relative, ReplaceFailureReason::NotUtf8);
        }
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

#[cfg(test)]
mod tests {
    use std::io::{Error, ErrorKind};
    use std::path::PathBuf;

    use super::ReplaceFailureReason;
    use creso_core::CoreError;

    #[test]
    fn write_errors_name_what_the_user_can_do_about_them() {
        let io = |kind| CoreError::Io(Error::new(kind, "disk is full"));
        let path = PathBuf::from("/p/a.txt");
        for (err, text) in [
            (io(ErrorKind::PermissionDenied), "permission denied"),
            (io(ErrorKind::NotFound), "file no longer exists"),
            (io(ErrorKind::ReadOnlyFilesystem), "read-only"),
            (io(ErrorKind::StorageFull), "disk is full"),
            (CoreError::ReadOnly { path: path.clone() }, "read-only"),
            (CoreError::Locked { path }, "read-only"),
        ] {
            let reason = ReplaceFailureReason::from_write_error(&err);
            assert_eq!(reason.to_string(), text, "{err:?}");
        }
    }
}
