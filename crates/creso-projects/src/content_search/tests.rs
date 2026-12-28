use std::error::Error;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use tempfile::tempdir;

use std::collections::HashSet;

use super::replace::replace_literal;
use super::{
    ReplaceFailureReason, SearchFileFilters, SearchOptions, SearchPathFilterError, SearchPattern,
    TextSearchResult, replace_project_text, search_project_text_with_progress,
};

/// Literal search like the project search panel, without progress callbacks.
fn search_with_filters(
    root: &Path,
    query: &str,
    case_sensitive: bool,
    max_results: usize,
    filters: SearchFileFilters<'_>,
) -> Result<TextSearchResult, SearchPathFilterError> {
    let pattern = SearchPattern::literal(query.trim(), case_sensitive);
    search_project_text_with_progress(root, &pattern, max_results, filters, |_| true)
}

fn search_filtered(
    root: &Path,
    query: &str,
    case_sensitive: bool,
    max_results: usize,
    include: &str,
    exclude: &str,
) -> Result<TextSearchResult, SearchPathFilterError> {
    let filters = SearchFileFilters {
        include,
        exclude,
        ..SearchFileFilters::default()
    };
    search_with_filters(root, query, case_sensitive, max_results, filters)
}

fn search(root: &Path, query: &str, case_sensitive: bool, max_results: usize) -> TextSearchResult {
    search_filtered(root, query, case_sensitive, max_results, "", "").unwrap_or_default()
}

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

    let insensitive = search(root, "hello", false, 50);
    assert_eq!(insensitive.hits.len(), 2);
    assert!(!insensitive.truncated);
    assert_eq!(insensitive.hits.first().map(|h| h.line_number), Some(1));
    assert_eq!(insensitive.hits.first().map(|h| h.column), Some(8));

    let sensitive = search(root, "Hello", true, 50);
    assert_eq!(sensitive.hits.len(), 1);
    assert_eq!(sensitive.hits.first().map(|h| h.line_number), Some(2));
    Ok(())
}

#[test]
fn respects_max_results_cap() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    fs::write(dir.path().join("many.txt"), "match\nmatch\nmatch\n")?;

    let res = search(dir.path(), "match", false, 2);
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

    let result = search_filtered(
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

    let result = search_filtered(root, "match", false, 50, "*.rs", "")?;
    assert_eq!(result.hits.len(), 3);

    let result = search_filtered(root, "match", false, 50, "", "src")?;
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
        search_filtered(root, "match", false, 5, "*.{rs,txt", ""),
        Err(SearchPathFilterError::Include(_))
    ));
    assert!(matches!(
        search_filtered(root, "match", false, 5, "", "file["),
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

    let result = search_filtered(root, "match", false, 10, ".md, .ts", ".d.ts")?;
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

    let included = search_filtered(root, "match", false, 10, "features.md:2", "")?;
    assert_eq!(included.hits.len(), 1);
    assert_eq!(
        included.hits.first().map(|hit| hit.relative_path.as_str()),
        Some("features.md")
    );
    assert_eq!(included.hits.first().map(|hit| hit.line_number), Some(2));

    let excluded = search_filtered(root, "match", false, 10, "", "features.md:2")?;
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

    let default = search_filtered(root, "match", false, 10, "*.md", "")?;
    assert_eq!(default.hits.len(), 1);
    assert_eq!(
        default.hits.first().map(|hit| hit.relative_path.as_str()),
        Some("README.md")
    );

    let showing_ignored = search_with_filters(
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
fn search_and_replace_apply_dot_ignore_only_when_respecting_ignore_rules()
-> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join(".ignore"), "notes.log\n")?;
    fs::write(root.join("a.md"), "needle\n")?;
    fs::write(root.join("notes.log"), "needle\n")?;
    let filters = |respect_gitignore| SearchFileFilters {
        include: "",
        exclude: "",
        respect_gitignore,
    };
    let searched = |respect: bool| -> Result<Vec<String>, Box<dyn Error>> {
        let result = search_with_filters(root, "needle", false, 10, filters(respect))?;
        let mut paths: Vec<String> = result
            .hits
            .into_iter()
            .map(|hit| hit.relative_path)
            .collect();
        paths.sort();
        Ok(paths)
    };
    assert_eq!(searched(true)?, ["a.md"]);
    assert_eq!(searched(false)?, ["a.md", "notes.log"]);

    let pattern = SearchPattern::literal("needle", false);
    let skip: HashSet<std::path::PathBuf> = HashSet::new();
    let respected = replace_project_text(root, &pattern, "pin", filters(true), &skip)?;
    assert_eq!(respected.files_changed, 1);
    assert_eq!(fs::read_to_string(root.join("notes.log"))?, "needle\n");
    let showing_ignored = replace_project_text(root, &pattern, "pin", filters(false), &skip)?;
    assert_eq!(showing_ignored.files_changed, 1);
    assert_eq!(fs::read_to_string(root.join("notes.log"))?, "pin\n");
    Ok(())
}

#[test]
fn never_searches_heavy_build_dirs_even_when_gitignore_disabled() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join(".gitignore"), "target/\n")?;
    fs::create_dir_all(root.join("target/debug"))?;
    fs::write(root.join("target/debug/hit.md"), "needle\n")?;
    fs::write(root.join("src.md"), "needle\n")?;

    let result = search_with_filters(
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
        &SearchPattern::literal("needle", false),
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
fn replace_literal_respects_case_folding() {
    let (sensitive, count) = replace_literal("Foo foo FOO", "foo", "bar", true);
    assert_eq!(sensitive, "Foo bar FOO");
    assert_eq!(count, 1);

    let (insensitive, count) = replace_literal("Foo foo FOO", "foo", "bar", false);
    assert_eq!(insensitive, "bar bar bar");
    assert_eq!(count, 3);
}

#[test]
fn open_replacements_follow_disk_scope() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let root = dir.path().join("project");
    fs::create_dir(&root)?;
    fs::write(root.join(".gitignore"), "ignored.rs\n")?;
    let paths = [
        "keep.rs",
        "ignored.rs",
        "excluded.rs",
        "other.txt",
        "../outside.rs",
    ]
    .map(|name| root.join(name));
    for path in &paths {
        fs::write(path, "hello")?;
    }
    let scope = super::scoped_replace_paths(
        &root,
        SearchFileFilters {
            include: "*.rs",
            exclude: "excluded.rs",
            respect_gitignore: true,
        },
        paths.to_vec(),
    )?;
    assert_eq!(scope, HashSet::from([root.join("keep.rs")]));
    Ok(())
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
        &SearchPattern::literal("hello", false),
        "hi",
        SearchFileFilters::default(),
        &skip_paths,
    )?;
    assert_eq!(summary.files_changed, 1);
    assert_eq!(summary.replacements, 2);
    assert_eq!(summary.failed, Vec::new());
    assert_eq!(fs::read_to_string(&keep)?, "hi world\nhi again\n");
    assert_eq!(fs::read_to_string(&skip)?, "hello open\n");
    Ok(())
}

#[cfg(unix)]
#[test]
fn replace_project_text_keeps_permissions_and_symlinks() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    let dir = tempdir()?;
    let root = dir.path();
    let script = root.join("run.sh");
    fs::write(&script, "echo hello\n")?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
    let link = root.join("run-link.sh");
    symlink("run.sh", &link)?;

    let summary = replace_project_text(
        root,
        &SearchPattern::literal("hello", true),
        "hi",
        SearchFileFilters::default(),
        &HashSet::<std::path::PathBuf>::new(),
    )?;

    assert_eq!(summary.files_changed, 1);
    assert_eq!(fs::read_to_string(&script)?, "echo hi\n");
    assert_eq!(fs::metadata(&script)?.permissions().mode() & 0o7777, 0o755);
    assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
    assert_eq!(fs::read_link(&link)?, Path::new("run.sh"));
    Ok(())
}

#[test]
fn replace_project_text_reports_files_it_could_not_change_but_not_skipped_ones()
-> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::create_dir_all(root.join("src"))?;
    let writable = root.join("src/writable.rs");
    let locked = root.join("src/locked.rs");
    fs::write(&writable, "hello\n")?;
    fs::write(&locked, "hello hello\n")?;
    let mut read_only = fs::metadata(&locked)?.permissions();
    read_only.set_readonly(true);
    fs::set_permissions(&locked, read_only)?;
    fs::write(root.join("src/latin1.txt"), b"hello \xE9\n")?;
    fs::write(root.join("src/latin1_other.txt"), b"other \xE9\n")?;
    // Skipped on purpose: binary, excluded by the filters.
    fs::write(root.join("src/data.bin"), b"\0hello\0")?;
    fs::write(root.join("src/excluded.md"), "hello\n")?;

    let summary = replace_project_text(
        root,
        &SearchPattern::literal("hello", true),
        "hi",
        SearchFileFilters {
            exclude: "*.md",
            ..SearchFileFilters::default()
        },
        &HashSet::<std::path::PathBuf>::new(),
    );

    let mut permissions = fs::metadata(&locked)?.permissions();
    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "test cleanup: lets tempdir remove the file again"
    )]
    permissions.set_readonly(false);
    fs::set_permissions(&locked, permissions)?;

    let summary = summary?;
    assert_eq!(summary.files_changed, 1);
    assert_eq!(summary.replacements, 1);
    assert_eq!(fs::read_to_string(&writable)?, "hi\n");
    assert_eq!(fs::read_to_string(&locked)?, "hello hello\n");
    let [latin1, failure] = summary.failed.as_slice() else {
        return Err(format!("unexpected failures: {:?}", summary.failed).into());
    };
    assert_eq!(latin1.relative_path, "src/latin1.txt");
    assert_eq!(latin1.reason, ReplaceFailureReason::NotUtf8);
    assert_eq!(fs::read(root.join("src/latin1.txt"))?, b"hello \xE9\n");
    assert_eq!(failure.relative_path, "src/locked.rs");
    assert_eq!(failure.reason, ReplaceFailureReason::ReadOnly);
    assert_eq!(failure.reason.to_string(), "read-only");
    assert!(failure.full_path.ends_with("src/locked.rs"));
    Ok(())
}

#[test]
fn regex_and_whole_word_search_report_the_first_match_per_line() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(
        root.join("a.rs"),
        "let count_total = 1;\nlet count = 22;\n// über count\n",
    )?;

    let regex = SearchPattern::new(
        r"count\s*=\s*(\d+)",
        SearchOptions {
            regex: true,
            ..SearchOptions::default()
        },
    )?;
    let result =
        search_project_text_with_progress(root, &regex, 10, SearchFileFilters::default(), |_| {
            true
        })?;
    let found: Vec<_> = result
        .hits
        .iter()
        .map(|hit| (hit.line_number, hit.column, hit.match_chars))
        .collect();
    assert_eq!(found, [(2, 5, 10)]);

    let whole_word = SearchPattern::new(
        "count",
        SearchOptions {
            whole_word: true,
            ..SearchOptions::default()
        },
    )?;
    let result = search_project_text_with_progress(
        root,
        &whole_word,
        10,
        SearchFileFilters::default(),
        |_| true,
    )?;
    let mut found: Vec<_> = result
        .hits
        .iter()
        .map(|hit| (hit.line_number, hit.column, hit.match_chars))
        .collect();
    found.sort_unstable();
    // `count_total` is one word; `über count` has its match at character 9.
    assert_eq!(found, [(2, 5, 5), (3, 9, 5)]);
    Ok(())
}

#[test]
fn replace_project_text_expands_capture_groups() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let file = dir.path().join("a.txt");
    fs::write(&file, "width=10\nheight=20\nwidthx=3\n")?;
    let pattern = SearchPattern::new(
        r"(?P<key>\w+)=(\d+)",
        SearchOptions {
            regex: true,
            whole_word: true,
            ..SearchOptions::default()
        },
    )?;
    let summary = replace_project_text(
        dir.path(),
        &pattern,
        "$2 ${key}",
        SearchFileFilters::default(),
        &HashSet::<std::path::PathBuf>::new(),
    )?;
    assert_eq!(summary.replacements, 3);
    assert_eq!(
        fs::read_to_string(&file)?,
        "10 width\n20 height\n3 widthx\n"
    );
    Ok(())
}

/// Search counts what it could not read, and Replace All lists it.
#[cfg(unix)]
#[test]
fn unreadable_files_and_folders_are_reported() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join("a.txt"), "hello\n")?;
    fs::write(root.join("locked.txt"), "hello\n")?;
    fs::create_dir(root.join("private"))?;
    fs::write(root.join("private/b.txt"), "hello\n")?;
    let lock = |mode: u32| -> std::io::Result<()> {
        fs::set_permissions(root.join("locked.txt"), fs::Permissions::from_mode(mode))?;
        fs::set_permissions(root.join("private"), fs::Permissions::from_mode(mode))
    };
    assert_eq!(search(root, "hello", true, 50).unreadable, 0);
    lock(0o000)?;
    if fs::read(root.join("locked.txt")).is_ok() {
        return lock(0o700).map_err(Into::into); // Root reads everything.
    }
    let found = search(root, "hello", true, 50);
    let replaced = replace_project_text(
        root,
        &SearchPattern::literal("hello", true),
        "hi",
        SearchFileFilters::default(),
        &HashSet::<std::path::PathBuf>::new(),
    );
    lock(0o700)?;

    assert_eq!((found.hits.len(), found.unreadable), (1, 2));
    let replaced = replaced?;
    assert_eq!(replaced.files_changed, 1);
    let failed: Vec<_> = replaced
        .failed
        .iter()
        .map(|failure| (failure.relative_path.as_str(), &failure.reason))
        .collect();
    assert_eq!(
        failed,
        [
            ("locked.txt", &ReplaceFailureReason::PermissionDenied),
            ("private", &ReplaceFailureReason::PermissionDenied),
        ]
    );
    Ok(())
}

/// The folder may not be written, so the save fails after the file was read.
#[cfg(unix)]
#[test]
fn a_failed_write_keeps_the_file_and_is_reported() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempdir()?;
    let folder = dir.path().join("src");
    let file = folder.join("a.txt");
    fs::create_dir(&folder)?;
    fs::write(&file, "hello\n")?;
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500))?;
    let blocked = fs::write(folder.join("probe"), "").is_err();
    let summary = replace_project_text(
        dir.path(),
        &SearchPattern::literal("hello", true),
        "hi",
        SearchFileFilters::default(),
        &HashSet::<std::path::PathBuf>::new(),
    );
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
    if !blocked {
        return Ok(()); // Root writes everywhere.
    }
    let summary = summary?;
    assert_eq!((summary.files_changed, summary.replacements), (0, 0));
    let [failure] = summary.failed.as_slice() else {
        return Err(format!("unexpected failures: {:?}", summary.failed).into());
    };
    assert_eq!(failure.relative_path, "src/a.txt");
    assert_eq!(failure.reason, ReplaceFailureReason::PermissionDenied);
    assert_eq!(fs::read_to_string(&file)?, "hello\n");
    Ok(())
}
