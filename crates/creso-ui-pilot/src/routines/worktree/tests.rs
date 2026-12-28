use std::fs;
use std::path::Path;

use creso_github::GhCli;

use super::{PrepareWorktree, prepare};
use crate::pilot::test_git as git;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A project cloned from a bare `origin` with one commit on `main`, and its first routine run.
fn setup(root: &Path) -> Result<PrepareWorktree, Box<dyn std::error::Error>> {
    git(root, &["init", "--quiet", "--bare", "origin.git"])?;
    git(root, &["clone", "--quiet", "origin.git", "project"])?;
    let project = root.join("project");
    commit(&project, "start")?;
    git(&project, &["push", "--quiet", "origin", "HEAD:main"])?;
    Ok(PrepareWorktree {
        project,
        worktree: root.join("data").join("routine-1"),
        branch: String::from("routine/deps-1"),
        base: Some(String::from("main")),
        gh: None,
    })
}

fn commit(dir: &Path, message: &str) -> Result<String, Box<dyn std::error::Error>> {
    git(dir, &["commit", "--quiet", "--allow-empty", "-m", message])?;
    git(dir, &["rev-parse", "HEAD"])
}

#[test]
fn a_run_starts_from_the_latest_base_on_its_own_branch() -> TestResult {
    let root = tempfile::tempdir()?;
    let input = setup(root.path())?;
    // Someone pushed to the base; the user's checkout does not know the commit yet.
    git(
        root.path(),
        &[
            "clone",
            "--quiet",
            "--branch",
            "main",
            "origin.git",
            "other",
        ],
    )?;
    let other = root.path().join("other");
    let latest = commit(&other, "pushed")?;
    git(&other, &["push", "--quiet", "origin", "HEAD:main"])?;
    let user_head = git(&input.project, &["rev-parse", "HEAD"])?;

    prepare(&input)?;

    assert_eq!(git(&input.worktree, &["rev-parse", "HEAD"])?, latest);
    let branch = git(&input.worktree, &["branch", "--show-current"])?;
    assert_eq!(branch, "routine/deps-1");
    assert_eq!(git(&input.project, &["rev-parse", "HEAD"])?, user_head);
    Ok(())
}

#[test]
fn without_a_known_base_a_run_starts_from_the_checked_out_commit() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut input = setup(root.path())?;
    let local = commit(&input.project, "not pushed")?;
    input.base = Some(String::from("  "));
    // Asking GitHub for the default branch fails, as without a network.
    input.gh = Some(GhCli::new(root.path().join("no-gh-here"), None));

    prepare(&input)?;

    assert_eq!(git(&input.worktree, &["rev-parse", "HEAD"])?, local);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_blank_base_setting_uses_the_default_branch_on_github() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut input = setup(root.path())?;
    let pushed = git(&input.project, &["rev-parse", "HEAD"])?;
    commit(&input.project, "not pushed")?;
    input.base = Some(String::from("  "));
    input.gh = Some(crate::pilot::fake_gh(
        root.path(),
        r#""repo view") echo '{"nameWithOwner":"o/r","defaultBranchRef":{"name":"main"}}' ;;"#,
    )?);

    prepare(&input)?;

    assert_eq!(git(&input.worktree, &["rev-parse", "HEAD"])?, pushed);
    Ok(())
}

#[test]
fn a_leftover_folder_git_does_not_know_is_replaced() -> TestResult {
    let root = tempfile::tempdir()?;
    let input = setup(root.path())?;
    fs::create_dir_all(&input.worktree)?;
    fs::write(input.worktree.join("rest.txt"), "left over\n")?;

    prepare(&input)?;

    assert!(!input.worktree.join("rest.txt").exists());
    assert!(input.worktree.join(".git").exists());
    Ok(())
}

#[test]
fn the_next_run_replaces_the_folder_and_keeps_the_earlier_commits() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut input = setup(root.path())?;
    prepare(&input)?;
    let work = commit(&input.worktree, "first run")?;
    fs::write(input.worktree.join("rest.txt"), "left over\n")?;

    input.branch = String::from("routine/deps-2");
    prepare(&input)?;

    assert!(!input.worktree.join("rest.txt").exists());
    assert_ne!(git(&input.worktree, &["rev-parse", "HEAD"])?, work);
    assert_eq!(git(&input.project, &["rev-parse", "routine/deps-1"])?, work);
    Ok(())
}

#[test]
fn a_base_that_is_not_on_the_remote_leaves_the_last_run_alone() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut input = setup(root.path())?;
    prepare(&input)?;
    fs::write(input.worktree.join("rest.txt"), "left over\n")?;

    input.branch = String::from("routine/deps-2");
    input.base = Some(String::from("nightshift"));
    let error = prepare(&input).err().ok_or("the base does not exist")?;

    assert!(error.contains("nightshift"), "{error}");
    assert!(input.worktree.join("rest.txt").is_file());
    Ok(())
}

#[test]
fn a_folder_without_a_repository_is_an_error() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut input = setup(root.path())?;
    input.project = root.path().join("plain");
    fs::create_dir(&input.project)?;

    assert!(prepare(&input).is_err());
    assert!(!input.worktree.exists());
    Ok(())
}
