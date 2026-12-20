use std::error::Error;
use std::fs;
use std::process::Command;

use crate::GitRepo;

fn git(dir: &std::path::Path, args: &[&str]) -> Result<(), Box<dyn Error>> {
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(args)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("git {args:?} failed").into())
    }
}

#[test]
fn reads_head_blobs_and_ignored_paths() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    git(dir.path(), &["init", "-q"])?;
    git(dir.path(), &["config", "core.autocrlf", "false"])?;
    let repo = GitRepo::discover(dir.path())?;
    assert_eq!(repo.head_oid()?, None);

    fs::write(dir.path().join(".gitignore"), "*.log\n")?;
    fs::write(dir.path().join("a.txt"), "committed\n")?;
    git(dir.path(), &["add", "."])?;
    git(dir.path(), &["commit", "-q", "-m", "init"])?;
    fs::write(dir.path().join("a.txt"), "changed\n")?;

    let head = repo.head_oid()?.ok_or("missing HEAD")?;
    assert_eq!(
        repo.worktree_blob(&head, "a.txt")?.as_deref(),
        Some(&b"committed\n"[..])
    );
    assert_eq!(repo.worktree_blob(&head, "missing.txt")?, None);
    assert!(
        repo.worktree_blob("invalid-revision", "missing.txt")
            .is_err()
    );

    let ignored = repo.ignored_paths(&["debug.log".into(), "a.txt".into()])?;
    assert!(ignored.contains("debug.log"));
    assert!(!ignored.contains("a.txt"));
    assert!(repo.ignored_paths(&["a.txt".into()])?.is_empty());
    Ok(())
}

#[test]
fn a_failed_smudge_filter_does_not_make_a_tracked_file_missing() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    git(dir.path(), &["init", "-q"])?;
    fs::create_dir(dir.path().join("docs"))?;
    fs::write(dir.path().join("docs/note.txt"), "committed\n")?;
    git(dir.path(), &["add", "."])?;
    git(dir.path(), &["commit", "-q", "-m", "init"])?;
    fs::write(
        dir.path().join(".gitattributes"),
        "docs/note.txt filter=broken\n",
    )?;
    git(dir.path(), &["config", "filter.broken.smudge", "exit 1"])?;
    git(dir.path(), &["config", "filter.broken.required", "true"])?;

    let repo = GitRepo::discover(dir.path())?;
    assert!(repo.worktree_blob("HEAD", "docs/note.txt").is_err());
    assert_eq!(repo.worktree_blob("HEAD", "docs/new.txt")?, None);
    Ok(())
}

/// Regression test for #194: names Git would C-quote and paths beyond a symbolic link.
#[cfg(unix)]
#[test]
fn ignored_paths_match_quoted_names_and_survive_rejected_paths() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    git(dir.path(), &["init", "-q"])?;
    fs::write(dir.path().join(".gitignore"), "*.log\n")?;
    fs::create_dir(dir.path().join("real"))?;
    std::os::unix::fs::symlink("real", dir.path().join("link"))?;
    git(dir.path(), &["add", "."])?;
    git(dir.path(), &["commit", "-q", "-m", "init"])?;
    let repo = GitRepo::discover(dir.path())?;

    let expected = [
        "a\"b.log",
        "back\\slash.log",
        "tab\tx.log",
        "new\nline.log",
        "ümlaut.log",
    ];
    let mut paths: Vec<String> = expected.map(String::from).to_vec();
    paths.push("keep\t\"me\".txt".into());
    let ignored = repo.ignored_paths(&paths)?;
    assert_eq!(ignored.len(), expected.len(), "{ignored:?}");
    assert!(expected.iter().all(|path| ignored.contains(*path)));

    let mut mixed: Vec<String> = (0..20).map(|n| format!("build/{n}.log")).collect();
    mixed.insert(7, "link/inner.log".into());
    mixed.push("src/main.rs".into());
    let ignored = repo.ignored_paths(&mixed)?;
    assert_eq!(ignored.len(), 20, "{ignored:?}");
    assert!(!ignored.contains("link/inner.log"));
    assert!(!ignored.contains("src/main.rs"));
    assert!(ignored.contains("build/0.log") && ignored.contains("build/19.log"));

    assert!(repo.ignored_paths(&["link/inner.log".into()])?.is_empty());
    Ok(())
}

#[test]
fn ignored_paths_handle_batches_larger_than_one_invocation() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    git(dir.path(), &["init", "-q"])?;
    fs::write(dir.path().join(".gitignore"), "target/\n")?;
    let repo = GitRepo::discover(dir.path())?;
    let long = "x".repeat(200);
    let paths: Vec<String> = (0..600)
        .map(|n| format!("target/{long}/{n}.o"))
        .chain((0..10).map(|n| format!("src/{n}.rs")))
        .collect();
    let ignored = repo.ignored_paths(&paths)?;
    assert_eq!(ignored.len(), 600);
    assert!(!ignored.contains("src/0.rs"));
    Ok(())
}

#[test]
fn ignored_paths_report_fatal_errors_that_name_no_path() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    git(dir.path(), &["init", "-q"])?;
    let repo = GitRepo::discover(dir.path())?;
    // A broken config makes every Git invocation exit 128 without naming a path.
    fs::write(dir.path().join(".git/config"), "[core\n")?;
    let paths: Vec<String> = (0..8).map(|n| format!("{n}.log")).collect();
    assert!(repo.ignored_paths(&paths).is_err());
    Ok(())
}
