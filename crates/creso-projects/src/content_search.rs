//! Fast `.gitignore`-aware project-wide text search (`Cmd+Shift+F`).

use std::fs;
use std::path::{Path, PathBuf};

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use ignore::WalkBuilder;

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

/// Searches all non-ignored UTF-8 text files under `root` for `query`.
pub fn search_project_text(
    root: &Path,
    query: &str,
    case_sensitive: bool,
    max_results: usize,
) -> TextSearchResult {
    search_text(
        root,
        query,
        case_sensitive,
        max_results,
        &GlobSet::empty(),
        GlobSet::empty(),
        true,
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
    let include = compile_patterns(filters.include).map_err(SearchPathFilterError::Include)?;
    let exclude = compile_patterns(filters.exclude).map_err(SearchPathFilterError::Exclude)?;
    Ok(search_text(
        root,
        query,
        case_sensitive,
        max_results,
        &include,
        exclude,
        filters.respect_gitignore,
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

fn search_text(
    root: &Path,
    query: &str,
    case_sensitive: bool,
    max_results: usize,
    include: &GlobSet,
    exclude: GlobSet,
    respect_gitignore: bool,
) -> TextSearchResult {
    let trimmed = query.trim();
    if trimmed.is_empty() || !root.is_dir() || max_results == 0 {
        return TextSearchResult::default();
    }

    let canonical_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let needle = if case_sensitive {
        trimmed.to_owned()
    } else {
        trimmed.to_ascii_lowercase()
    };

    let walk_root = canonical_root.clone();
    let walker = WalkBuilder::new(&canonical_root)
        .hidden(false)
        .require_git(false)
        .git_ignore(respect_gitignore)
        .git_global(respect_gitignore)
        .git_exclude(respect_gitignore)
        .filter_entry(move |entry| {
            !is_always_skipped_entry_name(entry.file_name())
                && (exclude.is_empty()
                    || entry
                        .path()
                        .strip_prefix(&walk_root)
                        .map_or(true, |path| !exclude.is_match(path)))
        })
        .build();

    let mut hits = Vec::new();
    let mut truncated = false;

    for entry in walker.flatten() {
        let path = entry.into_path();
        let relative = path.strip_prefix(&canonical_root).unwrap_or(&path);
        if !include.is_empty()
            && !relative
                .ancestors()
                .any(|path| !path.as_os_str().is_empty() && include.is_match(path))
        {
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.len() > MAX_SEARCH_FILE_BYTES {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        if is_likely_binary(&bytes) {
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };

        let relative_path = relative.to_string_lossy().replace('\\', "/");

        for (line_idx, line) in text.lines().enumerate() {
            if let Some(col) = find_column(line, &needle, case_sensitive) {
                if hits.len() >= max_results {
                    truncated = true;
                    return TextSearchResult { hits, truncated };
                }
                hits.push(TextSearchHit {
                    full_path: path.clone(),
                    relative_path: relative_path.clone(),
                    line_number: line_idx + 1,
                    column: col,
                    line_preview: make_preview(line),
                });
            }
        }
    }

    TextSearchResult { hits, truncated }
}

fn is_likely_binary(bytes: &[u8]) -> bool {
    let probe_len = bytes.len().min(BINARY_PROBE_BYTES);
    bytes
        .get(..probe_len)
        .is_some_and(|slice| slice.contains(&0))
}

fn find_column(line: &str, needle: &str, case_sensitive: bool) -> Option<usize> {
    if case_sensitive {
        let byte_idx = line.find(needle)?;
        let char_col = line
            .get(..byte_idx)
            .map_or(0, |prefix| prefix.chars().count());
        Some(char_col + 1)
    } else {
        let lowered = line.to_ascii_lowercase();
        let byte_idx = lowered.find(needle)?;
        let char_col = lowered
            .get(..byte_idx)
            .map_or(0, |prefix| prefix.chars().count());
        Some(char_col + 1)
    }
}

fn make_preview(line: &str) -> String {
    let trimmed = line.trim();
    let mut preview: String = trimmed.chars().take(MAX_PREVIEW_CHARS).collect();
    if trimmed.chars().count() > MAX_PREVIEW_CHARS {
        preview.push('…');
    }
    preview
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;
    use std::path::Path;

    use tempfile::tempdir;

    use super::{
        SearchFileFilters, SearchPathFilterError, search_project_text,
        search_project_text_filtered, search_project_text_with_filters,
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
}
