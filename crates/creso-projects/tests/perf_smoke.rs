//! Phase-4 performance smoke measurements (ignored by default).
//!
//! ```text
//! cargo test -p creso-projects --test perf_smoke -- --ignored --nocapture
//! ```

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use creso_projects::{scan_project_tree, search_project_text};
use tracing::info;

fn unique_temp(label: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!("creso-perf-{label}-{nonce}"))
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
#[ignore = "Phase-4 perf smoke; run manually before release"]
fn tree_index_this_repo_under_budget() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = root.canonicalize()?;
    let started = Instant::now();
    let index = scan_project_tree(&root, usize::MAX, true)?;
    let elapsed = started.elapsed();
    info!(files = index.files.len(), root = %root.display(), "tree index complete");
    // Budget: large-ish Rust workspace tree index with gitignore.
    report("tree_index_repo", elapsed, Duration::from_secs(8));
    Ok(())
}

#[test]
#[ignore = "Phase-4 perf smoke; run manually before release"]
fn content_search_this_repo_under_budget() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = root.canonicalize()?;
    let started = Instant::now();
    let hits = search_project_text(&root, "fn scan_project_tree", true, 200);
    let elapsed = started.elapsed();
    info!(hits = hits.hits.len(), "content search complete");
    report("content_search_repo", elapsed, Duration::from_secs(10));
    Ok(())
}

#[test]
#[ignore = "Phase-4 perf smoke; run manually before release"]
fn large_file_line_scan_under_budget() -> Result<(), Box<dyn std::error::Error>> {
    let dir = unique_temp("large-file");
    fs::create_dir_all(&dir)?;
    let path = dir.join("big.txt");
    // ~50 MiB of short lines (~1M lines of 50 bytes).
    let line = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWX\n";
    let mut body = String::with_capacity(50 * 1024 * 1024);
    while body.len() < 50 * 1024 * 1024 {
        body.push_str(line);
    }
    fs::write(&path, &body)?;
    let started = Instant::now();
    let text = fs::read_to_string(&path)?;
    let lines = text.lines().count();
    let elapsed = started.elapsed();
    info!(lines, bytes = body.len(), "large file read complete");
    report("large_file_read_50mb", elapsed, Duration::from_secs(5));
    fs::remove_dir_all(dir)?;
    Ok(())
}
