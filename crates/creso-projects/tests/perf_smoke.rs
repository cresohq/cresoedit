//! Performance smoke measurements for project indexing and search (ignored by default).
//!
//! ```text
//! cargo test -p creso-projects --test perf_smoke -- --ignored --nocapture
//! ```

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use creso_projects::{
    DEFAULT_MAX_INDEX_ENTRIES, SearchFileFilters, SearchPattern, TextSearchResult,
    scan_project_files, search_project_text_with_progress,
};
use tracing::info;

/// Files in the generated search tree.
const GENERATED_FILES: usize = 2_000;
/// Lines per generated file (~32 KiB each, ~64 MiB in total).
const GENERATED_LINES: usize = 550;

fn workspace_root() -> Result<PathBuf, Box<dyn Error>> {
    Ok(PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?)
}

fn search(
    root: &Path,
    query: &str,
    max_results: usize,
) -> Result<TextSearchResult, Box<dyn Error>> {
    let pattern = SearchPattern::literal(query, true);
    let filters = SearchFileFilters::default();
    Ok(search_project_text_with_progress(
        root,
        &pattern,
        max_results,
        filters,
        |_| true,
    )?)
}

fn report(label: &str, elapsed: Duration, budget: Duration) {
    let ok = if elapsed <= budget { "OK" } else { "OVER" };
    info!(%label, ?elapsed, ?budget, %ok, "perf smoke");
    assert!(
        elapsed <= budget,
        "{label} took {elapsed:?}, budget {budget:?}"
    );
}

#[test]
#[ignore = "perf smoke; run manually before release"]
fn quick_open_index_this_repo_under_budget() -> Result<(), Box<dyn Error>> {
    let root = workspace_root()?;
    let started = Instant::now();
    let files = scan_project_files(&root, DEFAULT_MAX_INDEX_ENTRIES, true);
    let elapsed = started.elapsed();
    info!(files = files.len(), root = %root.display(), "Quick Open index complete");
    assert_ne!(files.len(), 0);
    report("quick_open_index_repo", elapsed, Duration::from_secs(8));
    Ok(())
}

#[test]
#[ignore = "perf smoke; run manually before release"]
fn content_search_this_repo_under_budget() -> Result<(), Box<dyn Error>> {
    let root = workspace_root()?;
    let started = Instant::now();
    let result = search(&root, "fn scan_project_files", 200)?;
    let elapsed = started.elapsed();
    info!(hits = result.hits.len(), "content search complete");
    assert_ne!(result.hits.len(), 0);
    report("content_search_repo", elapsed, Duration::from_secs(10));
    Ok(())
}

#[test]
#[ignore = "perf smoke; run manually before release"]
fn content_search_large_generated_tree_under_budget() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let line = "let value = compute_something(alpha, beta, gamma); // filler\n";
    let body = line.repeat(GENERATED_LINES);
    for index in 0..GENERATED_FILES {
        let dir = temp.path().join(format!("pkg{:02}", index % 50));
        fs::create_dir_all(&dir)?;
        let mut text = body.clone();
        if index % 100 == 0 {
            text.push_str("fn needle_marker() {}\n");
        }
        fs::write(dir.join(format!("file{index:04}.rs")), text)?;
    }

    let started = Instant::now();
    let result = search(temp.path(), "needle_marker", 200)?;
    let elapsed = started.elapsed();
    info!(hits = result.hits.len(), "generated tree search complete");
    assert_eq!(result.hits.len(), GENERATED_FILES / 100);
    report(
        "content_search_generated_64mb",
        elapsed,
        Duration::from_secs(10),
    );
    Ok(())
}
