use std::collections::HashSet;
use std::error::Error;
use std::fs;
use std::process::Command;
use std::time::Instant;

use tempfile::tempdir;

use super::{DEFAULT_MAX_INDEX_ENTRIES, scan_project_files, scan_project_tree};
use crate::tree::flatten_visible_rows;

fn git(root: &std::path::Path, args: &[&str]) -> Result<(), Box<dyn Error>> {
    let status = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Creso Test")
        .env("GIT_AUTHOR_EMAIL", "test@creso.local")
        .env("GIT_COMMITTER_NAME", "Creso Test")
        .env("GIT_COMMITTER_EMAIL", "test@creso.local")
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("git {args:?} failed with {status}").into())
    }
}

fn init_git_repo(root: &std::path::Path) -> Result<(), Box<dyn Error>> {
    git(root, &["init", "-q"])?;
    git(root, &["config", "core.autocrlf", "false"])?;
    Ok(())
}

#[test]
fn scans_directories_first_and_respects_gitignore() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();

    // Initialize a fake .git directory so `ignore` honors .gitignore files.
    fs::create_dir_all(root.join(".git"))?;
    fs::write(root.join(".gitignore"), "ignored_dir/\n*.log\n")?;
    fs::create_dir_all(root.join("ignored_dir"))?;
    fs::write(root.join("ignored_dir/secret.rs"), "")?;
    fs::write(root.join("debug.log"), "")?;

    fs::create_dir_all(root.join("src"))?;
    fs::write(root.join("src/main.rs"), "fn main() {}\n")?;
    fs::write(root.join("Cargo.toml"), "[package]\n")?;

    let index = scan_project_tree(root, DEFAULT_MAX_INDEX_ENTRIES, true)?;
    let rel_paths: Vec<&str> = index
        .files
        .iter()
        .map(|f| f.relative_path.as_str())
        .collect();

    assert!(rel_paths.contains(&"src/main.rs"));
    assert!(rel_paths.contains(&"Cargo.toml"));
    assert!(!rel_paths.contains(&"debug.log"));
    assert!(!rel_paths.contains(&"ignored_dir/secret.rs"));

    // Directories must sort ahead of files.
    let first_child = index.root.children.first().ok_or("expected child")?;
    assert!(first_child.is_dir);
    assert_eq!(first_child.name, "src");

    // Flattening collapsed vs expanded.
    let mut expanded = HashSet::new();
    let collapsed = flatten_visible_rows(&index.root, &expanded);
    assert!(!collapsed.iter().any(|row| row.name == "main.rs"));

    expanded.insert(first_child.path.clone());
    let open = flatten_visible_rows(&index.root, &expanded);
    assert!(
        open.iter()
            .any(|row| row.name == "main.rs" && row.depth == 1)
    );
    Ok(())
}

#[test]
fn scan_skips_internal_autosave_temp_files() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    fs::write(root.join("main.rs"), "fn main() {}\n")?;
    fs::write(root.join(".main.rs.creso-tmp-999-123456"), "tmp\n")?;

    let index = scan_project_tree(root, DEFAULT_MAX_INDEX_ENTRIES, true)?;
    let names: Vec<&str> = index
        .root
        .children
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(names, ["main.rs"]);
    Ok(())
}

#[test]
fn scan_can_include_gitignored_entries_when_requested() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    fs::create_dir_all(root.join(".git"))?;
    fs::write(root.join(".gitignore"), "ignored/\n")?;
    fs::create_dir_all(root.join("ignored"))?;
    fs::write(
        root.join("ignored/visible_when_unignored.rs"),
        "fn x() {}\n",
    )?;

    let respected = scan_project_tree(root, DEFAULT_MAX_INDEX_ENTRIES, true)?;
    let ignored = scan_project_tree(root, DEFAULT_MAX_INDEX_ENTRIES, false)?;

    assert!(
        !respected
            .files
            .iter()
            .map(|f| f.relative_path.as_str())
            .any(|path| path == "ignored/visible_when_unignored.rs")
    );
    assert!(
        ignored
            .files
            .iter()
            .map(|f| f.relative_path.as_str())
            .any(|path| path == "ignored/visible_when_unignored.rs")
    );
    Ok(())
}

#[test]
fn scan_applies_dot_ignore_only_when_respecting_ignore_rules() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    fs::write(root.join(".ignore"), "notes.log\n")?;
    fs::write(root.join("a.rs"), "fn a() {}\n")?;
    fs::write(root.join("notes.log"), "log\n")?;

    let paths = |respect: bool| -> Vec<String> {
        let mut paths: Vec<String> = scan_project_files(root, DEFAULT_MAX_INDEX_ENTRIES, respect)
            .into_iter()
            .map(|file| file.relative_path)
            .collect();
        paths.sort();
        paths
    };
    assert_eq!(paths(true), [".ignore", "a.rs"]);
    assert_eq!(paths(false), [".ignore", "a.rs", "notes.log"]);
    Ok(())
}

#[test]
fn scan_still_skips_heavy_dirs_when_gitignore_disabled() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    fs::create_dir_all(root.join(".git"))?;
    fs::write(root.join(".gitignore"), "target/\nsecret/\n")?;
    fs::create_dir_all(root.join("target/debug"))?;
    fs::write(root.join("target/debug/blob.o"), "")?;
    fs::create_dir_all(root.join("node_modules/pkg"))?;
    fs::write(root.join("node_modules/pkg/index.js"), "")?;
    fs::create_dir_all(root.join("secret"))?;
    fs::write(root.join("secret/token.env"), "TOKEN=1\n")?;
    fs::write(root.join("src.rs"), "")?;

    let index = scan_project_tree(root, DEFAULT_MAX_INDEX_ENTRIES, false)?;
    let rel_paths: Vec<&str> = index
        .files
        .iter()
        .map(|f| f.relative_path.as_str())
        .collect();

    assert!(rel_paths.contains(&"src.rs"));
    assert!(rel_paths.contains(&"secret/token.env"));
    assert!(!rel_paths.iter().any(|path| path.starts_with("target/")));
    assert!(
        !rel_paths
            .iter()
            .any(|path| path.starts_with("node_modules/"))
    );
    assert!(
        !index
            .root
            .children
            .iter()
            .any(|node| node.name == "target" || node.name == "node_modules")
    );
    Ok(())
}

#[test]
fn scan_caps_files_and_stops_walking() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    fs::create_dir_all(root.join("many"))?;
    for index in 0..400 {
        fs::write(root.join("many").join(format!("f{index:03}.rs")), "")?;
    }

    let started = Instant::now();
    let index = scan_project_tree(root, 50, false)?;
    let elapsed = started.elapsed();

    assert!(index.truncated);
    assert_eq!(index.files.len(), 50);
    // Cap must abort the walk; a full 400-file scan of this tiny tree is well under 50ms,
    // so a generous budget still guards against regressions that keep walking forever.
    assert!(
        elapsed.as_millis() < 2_000,
        "capped scan took too long: {elapsed:?}"
    );
    Ok(())
}

#[test]
fn scan_caps_files_but_keeps_directory_structure() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    fs::create_dir_all(root.join("a/deep"))?;
    fs::create_dir_all(root.join("z"))?;
    fs::write(root.join("a/deep/first.rs"), "")?;
    fs::write(root.join("z/second.rs"), "")?;

    let index = scan_project_tree(root, 1, false)?;
    assert!(index.truncated);
    let [file] = index.files.as_slice() else {
        return Err("expected one indexed file".into());
    };
    assert!(matches!(
        file.relative_path.as_str(),
        "a/deep/first.rs" | "z/second.rs"
    ));
    // Early walk stop may leave later sibling dirs undiscovered once the file cap hits.
    assert!(
        index
            .root
            .children
            .iter()
            .any(|node| { matches!(node.name.as_str(), "a" | "z") && node.is_dir })
    );
    assert!(!scan_project_tree(root, 2, false)?.truncated);
    Ok(())
}

#[test]
fn scan_includes_git_tracked_files_even_when_gitignored() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    init_git_repo(root)?;
    fs::write(root.join(".gitignore"), "typo3conf/\n")?;
    fs::create_dir_all(root.join("typo3conf"))?;
    fs::write(
        root.join("typo3conf/LocalConfiguration.php"),
        "<?php return [];\n",
    )?;
    fs::write(root.join("typo3conf/untracked.php"), "<?php\n")?;
    fs::write(root.join("readme.md"), "hi\n")?;
    git(
        root,
        &[
            "add",
            "-f",
            ".gitignore",
            "readme.md",
            "typo3conf/LocalConfiguration.php",
        ],
    )?;

    let files = scan_project_files(root, DEFAULT_MAX_INDEX_ENTRIES, true);
    let rel_paths: HashSet<&str> = files.iter().map(|f| f.relative_path.as_str()).collect();

    assert!(rel_paths.contains("readme.md"));
    assert!(
        rel_paths.contains("typo3conf/LocalConfiguration.php"),
        "tracked gitignored files must appear in Quick Open"
    );
    assert!(
        !rel_paths.contains("typo3conf/untracked.php"),
        "untracked gitignored files must stay hidden when respecting gitignore"
    );
    Ok(())
}

#[test]
fn scan_cap_prefers_tracked_files_over_ignored_noise() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    init_git_repo(root)?;
    fs::write(root.join(".gitignore"), "noise/\n")?;
    fs::create_dir_all(root.join("conf"))?;
    fs::write(root.join("conf/LocalConfiguration.php"), "<?php\n")?;
    fs::create_dir_all(root.join("noise"))?;
    for index in 0..80 {
        fs::write(root.join("noise").join(format!("blob{index:03}.tmp")), "")?;
    }
    git(
        root,
        &["add", "-f", ".gitignore", "conf/LocalConfiguration.php"],
    )?;

    // Show ignored files so the walk would otherwise burn the entire cap on noise/.
    let files = scan_project_files(root, 5, false);
    assert_eq!(files.len(), 5);
    assert!(
        files
            .iter()
            .any(|file| file.relative_path == "conf/LocalConfiguration.php"),
        "tracked files must survive the index cap ahead of ignored junk"
    );
    Ok(())
}
