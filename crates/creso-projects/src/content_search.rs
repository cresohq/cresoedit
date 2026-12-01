//! Fast `.gitignore`-aware project-wide text search (`Cmd+Shift+F`).
//!
//! Uses parallel directory walking (ripgrep's `ignore` crate) and byte-level
//! matching so results can stream to the UI without waiting for a full scan.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use creso_core::atomic_write;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use ignore::{WalkBuilder, WalkState};
use memchr::memmem;

use crate::skip::is_always_skipped_entry_name;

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

/// Invalid glob in one of the project search fields.
#[derive(Debug, thiserror::Error)]
pub enum SearchPathFilterError {
    #[error("Files to include: {0}")]
    Include(#[source] globset::Error),
    #[error("Files to exclude: {0}")]
    Exclude(#[source] globset::Error),
}

/// File selection for project-wide text search.
#[derive(Debug, Clone, Copy)]
pub struct SearchFileFilters<'a> {
    pub include: &'a str,
    pub exclude: &'a str,
    pub respect_gitignore: bool,
}

impl Default for SearchFileFilters<'_> {
    fn default() -> Self {
        Self {
            include: "",
            exclude: "",
            respect_gitignore: true,
        }
    }
}

struct SearchRun<'a> {
    root: &'a Path,
    query: &'a str,
    case_sensitive: bool,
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
            query,
            case_sensitive,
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
    search_project_text_with_progress(root, query, case_sensitive, max_results, filters, |_| true)
}

/// Like [`search_project_text_with_filters`], but invokes `on_batch` as matches are found.
///
/// `on_batch` may be called from walk worker threads. Return `false` to cancel the search early.
///
/// # Errors
///
/// Returns the corresponding field error if an include or exclude glob cannot be compiled.
pub fn search_project_text_with_progress(
    root: &Path,
    query: &str,
    case_sensitive: bool,
    max_results: usize,
    filters: SearchFileFilters<'_>,
    on_batch: impl Fn(&[TextSearchHit]) -> bool + Send + Sync + 'static,
) -> Result<TextSearchResult, SearchPathFilterError> {
    let include = compile_patterns(filters.include).map_err(SearchPathFilterError::Include)?;
    let exclude = compile_patterns(filters.exclude).map_err(SearchPathFilterError::Exclude)?;
    Ok(search_text(
        SearchRun {
            root,
            query,
            case_sensitive,
            max_results,
            include: &include,
            exclude,
            respect_gitignore: filters.respect_gitignore,
        },
        on_batch,
    ))
}

fn compile_patterns(input: &str) -> Result<GlobSet, globset::Error> {
    let mut builder = GlobSetBuilder::new();
    let mut brace_depth = 0usize;
    let mut in_class = false;
    let mut escaped = false;
    let patterns = input.split(|character| {
        if escaped {
            escaped = false;
            return false;
        }
        match character {
            '\\' => escaped = true,
            '[' => in_class = true,
            ']' => in_class = false,
            '{' if !in_class => brace_depth += 1,
            '}' if !in_class => brace_depth = brace_depth.saturating_sub(1),
            ',' => return !in_class && brace_depth == 0,
            _ => {}
        }
        false
    });

    for pattern in patterns
        .map(str::trim)
        .filter(|pattern| !pattern.is_empty())
    {
        let pattern = strip_result_line_number(pattern);
        let glob = match pattern.trim_end_matches('/') {
            "." | "**" => "**".to_owned(),
            extension if extension == pattern && is_extension_shorthand(extension) => {
                format!("**/*{extension}")
            }
            pattern if pattern.starts_with("**/") => pattern.to_owned(),
            pattern => pattern
                .strip_prefix("./")
                .map_or_else(|| format!("**/{pattern}"), str::to_owned),
        };
        builder.add(
            GlobBuilder::new(&glob)
                .literal_separator(true)
                .backslash_escape(true)
                .case_insensitive(cfg!(any(target_os = "macos", windows)))
                .build()?,
        );
    }
    builder.build()
}

fn is_extension_shorthand(pattern: &str) -> bool {
    pattern.strip_prefix('.').is_some_and(|extension| {
        extension.split('.').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|character| character.is_alphanumeric() || matches!(character, '_' | '-'))
        })
    })
}

fn strip_result_line_number(pattern: &str) -> &str {
    if let Some((path, line)) = pattern.rsplit_once(':')
        && !path.is_empty()
        && !path.contains(['*', '?', '[', '{', '\\'])
        && !line.is_empty()
        && line.bytes().all(|byte| byte.is_ascii_digit())
    {
        return path;
    }
    pattern
}

type SearchBatchCallback = Arc<dyn Fn(&[TextSearchHit]) -> bool + Send + Sync>;

struct SearchShared {
    root: Arc<PathBuf>,
    include: Arc<GlobSet>,
    needle: Vec<u8>,
    case_sensitive: bool,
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
    let trimmed = run.query.trim();
    if trimmed.is_empty() || !run.root.is_dir() || run.max_results == 0 {
        return TextSearchResult::default();
    }

    let shared = Arc::new(SearchShared {
        root: Arc::new(
            run.root
                .canonicalize()
                .unwrap_or_else(|_| run.root.to_path_buf()),
        ),
        include: Arc::new(run.include.clone()),
        needle: trimmed.as_bytes().to_vec(),
        case_sensitive: run.case_sensitive,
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
        &shared.needle,
        shared.case_sensitive,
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
    needle: &[u8],
    case_sensitive: bool,
    max_hits: usize,
) -> Vec<TextSearchHit> {
    let mut hits = Vec::new();
    if max_hits == 0 || needle.is_empty() {
        return hits;
    }

    let finder = case_sensitive.then(|| memmem::Finder::new(needle));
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

        if let Some(byte_idx) = find_in_line(line, needle, case_sensitive, finder.as_ref()) {
            hits.push(TextSearchHit {
                full_path: path.to_path_buf(),
                relative_path: relative_path.to_owned(),
                line_number,
                column: utf8_column(line, byte_idx),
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

fn find_in_line(
    line: &[u8],
    needle: &[u8],
    case_sensitive: bool,
    finder: Option<&memmem::Finder<'_>>,
) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    if case_sensitive {
        return finder.map_or_else(|| memmem::find(line, needle), |finder| finder.find(line));
    }
    ascii_find_ignore_case(line, needle)
}

fn ascii_find_ignore_case(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let nlen = needle.len();
    if nlen == 0 {
        return Some(0);
    }
    if nlen > haystack.len() {
        return None;
    }

    let first_lo = needle.first()?.to_ascii_lowercase();
    let first_up = first_lo.to_ascii_uppercase();
    let mut start = 0usize;
    while start + nlen <= haystack.len() {
        let rest = haystack.get(start..)?;
        let rel = if first_lo == first_up {
            memchr::memchr(first_lo, rest)?
        } else {
            memchr::memchr2(first_lo, first_up, rest)?
        };
        let abs = start + rel;
        if haystack
            .get(abs..abs + nlen)
            .is_some_and(|window| window.eq_ignore_ascii_case(needle))
        {
            return Some(abs);
        }
        start = abs + 1;
    }
    None
}

fn utf8_column(line: &[u8], byte_idx: usize) -> usize {
    let prefix = line.get(..byte_idx).unwrap_or(&[]);
    String::from_utf8_lossy(prefix).chars().count() + 1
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

/// Counts and applies a literal project-search replacement inside one buffer.
///
/// Case folding matches [`search_project_text`]: ASCII-only when `case_sensitive` is false.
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

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use tempfile::tempdir;

    use std::collections::HashSet;

    use super::{
        SearchFileFilters, SearchPathFilterError, replace_all_in_text, replace_project_text,
        search_project_text, search_project_text_filtered, search_project_text_with_filters,
        search_project_text_with_progress,
    };

    #[test]
    fn finds_matches_with_line_and_column_and_skips_binary() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let root = dir.path();

        fs::create_dir_all(root.join("src"))?;
        fs::write(
            root.join("src/lib.rs"),
            "pub fn hello_world() {\n    let greeting = \"Hello Creso\";\n}\n",
        )?;
        fs::write(root.join("src/binary.bin"), b"\0\x01hello\0\x02")?;

        let insensitive = search_project_text(root, "hello", false, 50);
        assert_eq!(insensitive.hits.len(), 2);
        assert!(!insensitive.truncated);
        assert_eq!(insensitive.hits.first().map(|h| h.line_number), Some(1));
        assert_eq!(insensitive.hits.first().map(|h| h.column), Some(8));

        let sensitive = search_project_text(root, "Hello", true, 50);
        assert_eq!(sensitive.hits.len(), 1);
        assert_eq!(sensitive.hits.first().map(|h| h.line_number), Some(2));
        Ok(())
    }

    #[test]
    fn respects_max_results_cap() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        fs::write(dir.path().join("many.txt"), "match\nmatch\nmatch\n")?;

        let res = search_project_text(dir.path(), "match", false, 2);
        assert_eq!(res.hits.len(), 2);
        assert!(res.truncated);
        Ok(())
    }

    #[test]
    fn filters_globs_and_directories_before_counting_hits() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let root = dir.path();
        for file in [
            "src/main.rs",
            "src/fixture.rs",
            "src/nested/fixture.txt",
            "other/src/main.rs",
            "other/config.toml",
            "other/config.json",
            "other/config.yaml",
        ] {
            let path = root.join(file);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, "match\n")?;
        }

        let result = search_project_text_filtered(
            root,
            "match",
            false,
            3,
            "./src/, *.{toml,json}",
            "nested, fixture.rs",
        )?;
        let mut paths: Vec<_> = result
            .hits
            .iter()
            .map(|hit| hit.relative_path.as_str())
            .collect();
        paths.sort_unstable();
        assert_eq!(
            paths,
            ["other/config.json", "other/config.toml", "src/main.rs"]
        );
        assert!(!result.truncated);

        let result = search_project_text_filtered(root, "match", false, 50, "*.rs", "")?;
        assert_eq!(result.hits.len(), 3);

        let result = search_project_text_filtered(root, "match", false, 50, "", "src")?;
        assert_eq!(result.hits.len(), 3);
        assert!(
            result
                .hits
                .iter()
                .all(|hit| hit.relative_path.starts_with("other/config."))
        );
        Ok(())
    }

    #[test]
    fn reports_the_field_with_an_invalid_glob() {
        let root = Path::new(".");
        assert!(matches!(
            search_project_text_filtered(root, "match", false, 5, "*.{rs,txt", ""),
            Err(SearchPathFilterError::Include(_))
        ));
        assert!(matches!(
            search_project_text_filtered(root, "match", false, 5, "", "file["),
            Err(SearchPathFilterError::Exclude(_))
        ));
    }

    #[test]
    fn accepts_bare_extensions_in_both_filters() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let root = dir.path();
        fs::create_dir(root.join("docs"))?;
        for path in [
            "README.md",
            "docs/guide.md",
            "docs/sample.d.ts",
            "docs/guide.txt",
        ] {
            fs::write(root.join(path), "match\n")?;
        }

        let result = search_project_text_filtered(root, "match", false, 10, ".md, .ts", ".d.ts")?;
        let mut paths: Vec<_> = result
            .hits
            .iter()
            .map(|hit| hit.relative_path.as_str())
            .collect();
        paths.sort_unstable();
        assert_eq!(paths, ["README.md", "docs/guide.md"]);
        Ok(())
    }

    #[test]
    fn accepts_result_paths_with_line_numbers_in_both_filters() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let root = dir.path();
        fs::write(root.join("features.md"), "one\nmatch\n")?;
        fs::write(root.join("README.md"), "match\n")?;

        let included = search_project_text_filtered(root, "match", false, 10, "features.md:2", "")?;
        assert_eq!(included.hits.len(), 1);
        assert_eq!(
            included.hits.first().map(|hit| hit.relative_path.as_str()),
            Some("features.md")
        );
        assert_eq!(included.hits.first().map(|hit| hit.line_number), Some(2));

        let excluded = search_project_text_filtered(root, "match", false, 10, "", "features.md:2")?;
        assert_eq!(excluded.hits.len(), 1);
        assert_eq!(
            excluded.hits.first().map(|hit| hit.relative_path.as_str()),
            Some("README.md")
        );
        Ok(())
    }

    #[test]
    fn applies_gitignore_by_default_and_can_show_ignored_files() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let root = dir.path();
        fs::write(root.join(".gitignore"), "ignored/\n")?;
        fs::create_dir(root.join("ignored"))?;
        fs::write(root.join("ignored/match.md"), "match\n")?;
        fs::write(root.join("ignored/excluded.md"), "match\n")?;
        fs::write(root.join("README.md"), "match\n")?;

        let default = search_project_text_filtered(root, "match", false, 10, "*.md", "")?;
        assert_eq!(default.hits.len(), 1);
        assert_eq!(
            default.hits.first().map(|hit| hit.relative_path.as_str()),
            Some("README.md")
        );

        let showing_ignored = search_project_text_with_filters(
            root,
            "match",
            false,
            10,
            SearchFileFilters {
                include: "*.md",
                exclude: "excluded.md",
                respect_gitignore: false,
            },
        )?;
        let mut paths: Vec<_> = showing_ignored
            .hits
            .iter()
            .map(|hit| hit.relative_path.as_str())
            .collect();
        paths.sort_unstable();
        assert_eq!(paths, ["README.md", "ignored/match.md"]);
        Ok(())
    }

    #[test]
    fn never_searches_heavy_build_dirs_even_when_gitignore_disabled() -> Result<(), Box<dyn Error>>
    {
        let dir = tempdir()?;
        let root = dir.path();
        fs::write(root.join(".gitignore"), "target/\n")?;
        fs::create_dir_all(root.join("target/debug"))?;
        fs::write(root.join("target/debug/hit.md"), "needle\n")?;
        fs::write(root.join("src.md"), "needle\n")?;

        let result = search_project_text_with_filters(
            root,
            "needle",
            false,
            10,
            SearchFileFilters {
                include: "",
                exclude: "",
                respect_gitignore: false,
            },
        )?;
        assert_eq!(result.hits.len(), 1);
        assert_eq!(
            result.hits.first().map(|hit| hit.relative_path.as_str()),
            Some("src.md")
        );
        Ok(())
    }

    #[test]
    fn progress_callback_streams_batches_and_can_cancel() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let root = dir.path();
        fs::create_dir_all(root.join("a"))?;
        fs::create_dir_all(root.join("b"))?;
        fs::write(root.join("a/one.txt"), "needle\n")?;
        fs::write(root.join("b/two.txt"), "needle\n")?;

        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_for_callback = Arc::clone(&seen);
        let result = search_project_text_with_progress(
            root,
            "needle",
            false,
            10,
            SearchFileFilters::default(),
            move |batch| {
                if let Ok(mut guard) = seen_for_callback.lock() {
                    guard.extend(batch.iter().map(|hit| hit.relative_path.clone()));
                }
                false
            },
        )?;

        let streamed = match Arc::try_unwrap(seen) {
            Ok(mutex) => match mutex.into_inner() {
                Ok(paths) => paths,
                Err(poisoned) => poisoned.into_inner(),
            },
            Err(shared) => match shared.lock() {
                Ok(guard) => guard.clone(),
                Err(poisoned) => poisoned.into_inner().clone(),
            },
        };
        assert_ne!(streamed.len(), 0);
        assert_ne!(result.hits.len(), 0);
        assert!(result.hits.len() <= 2);
        Ok(())
    }

    #[test]
    fn replace_all_in_text_respects_case_folding() {
        let (sensitive, count) = replace_all_in_text("Foo foo FOO", "foo", "bar", true);
        assert_eq!(sensitive, "Foo bar FOO");
        assert_eq!(count, 1);

        let (insensitive, count) = replace_all_in_text("Foo foo FOO", "foo", "bar", false);
        assert_eq!(insensitive, "bar bar bar");
        assert_eq!(count, 3);
    }

    #[test]
    fn replace_project_text_writes_matches_and_skips_paths() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let root = dir.path();
        fs::create_dir_all(root.join("src"))?;
        let keep = root.join("src/keep.rs");
        let skip = root.join("src/skip.rs");
        fs::write(&keep, "hello world\nhello again\n")?;
        fs::write(&skip, "hello open\n")?;

        let mut skip_paths = HashSet::new();
        skip_paths.insert(skip.clone());

        let summary = replace_project_text(
            root,
            "hello",
            "hi",
            false,
            SearchFileFilters::default(),
            &skip_paths,
        )?;
        assert_eq!(summary.files_changed, 1);
        assert_eq!(summary.replacements, 2);
        assert_eq!(fs::read_to_string(&keep)?, "hi world\nhi again\n");
        assert_eq!(fs::read_to_string(&skip)?, "hello open\n");
        Ok(())
    }
}
