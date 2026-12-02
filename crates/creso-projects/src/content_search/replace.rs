use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use creso_core::atomic_write;
use globset::GlobSet;
use ignore::{WalkBuilder, WalkState};

use super::{
    MAX_SEARCH_FILE_BYTES, SearchFileFilters, SearchPathFilterError, ascii_find_ignore_case,
    filters::compile_patterns, is_likely_binary,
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
    let query = query.trim();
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProjectTextReplaceSummary {
    /// Files whose contents changed on disk.
    pub files_changed: usize,
    /// Total replacements written.
    pub replacements: usize,
}

/// Replaces every project-search match under `root`, skipping `skip_paths`.
///
/// Paths in `skip_paths` should be absolute (canonical when possible); open editor
/// buffers are expected to be updated by the caller instead.
///
/// # Errors
///
/// Returns the corresponding field error if an include or exclude glob cannot be compiled.
pub fn replace_project_text<S: ::std::hash::BuildHasher>(
    root: &Path,
    query: &str,
    replacement: &str,
    case_sensitive: bool,
    filters: SearchFileFilters<'_>,
    skip_paths: &HashSet<PathBuf, S>,
) -> Result<ProjectTextReplaceSummary, SearchPathFilterError> {
    let include = compile_patterns(filters.include).map_err(SearchPathFilterError::Include)?;
    let exclude = compile_patterns(filters.exclude).map_err(SearchPathFilterError::Exclude)?;
    let trimmed = query.trim();
    if trimmed.is_empty() || !root.is_dir() {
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
        query: trimmed.to_owned(),
        replacement: replacement.to_owned(),
        case_sensitive,
        skip: Arc::new(skip),
        files_changed: AtomicUsize::new(0),
        replacements: AtomicUsize::new(0),
    });
    let exclude_for_filter = Arc::new(exclude);
    let walk_root = Arc::clone(&shared.root);

    WalkBuilder::new(shared.root.as_path())
        .hidden(false)
        .require_git(false)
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

    Ok(ProjectTextReplaceSummary {
        files_changed: shared.files_changed.load(Ordering::Relaxed),
        replacements: shared.replacements.load(Ordering::Relaxed),
    })
}

struct ReplaceShared {
    root: Arc<PathBuf>,
    include: Arc<GlobSet>,
    query: String,
    replacement: String,
    case_sensitive: bool,
    skip: Arc<HashSet<PathBuf>>,
    files_changed: AtomicUsize,
    replacements: AtomicUsize,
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

    let (replaced, count) = replace_all_in_text(
        text,
        &shared.query,
        &shared.replacement,
        shared.case_sensitive,
    );
    if count == 0 || replaced == text {
        return WalkState::Continue;
    }
    if atomic_write(path, replaced.as_bytes()).is_err() {
        return WalkState::Continue;
    }
    shared.files_changed.fetch_add(1, Ordering::Relaxed);
    shared.replacements.fetch_add(count, Ordering::Relaxed);
    WalkState::Continue
}
