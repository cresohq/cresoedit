//! Regression tests for #341: preparing an issue never overwrites work an earlier run left.

use std::path::Path;
use std::process::Command;

use creso_git::GitRepo;

use super::{Checkout, Prepared, prepare_checkout};

type TestResult = Result<(), Box<dyn std::error::Error>>;

pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String, Box<dyn std::error::Error>> {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(dir)
        .output()?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        Err(format!(
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        )
        .into())
    }
}

/// A project cloned from a bare `origin` with one commit on `main`, and the issue checkout.
pub(in crate::pilot) fn setup(root: &Path) -> Result<Checkout, Box<dyn std::error::Error>> {
    git(root, &["init", "--quiet", "--bare", "origin.git"])?;
    git(root, &["clone", "--quiet", "origin.git", "project"])?;
    let project = root.join("project");
    git(
        &project,
        &["commit", "--quiet", "--allow-empty", "-m", "start"],
    )?;
    git(&project, &["push", "--quiet", "origin", "HEAD:main"])?;
    Ok(Checkout {
        project,
        issue: 7,
        base: String::from("main"),
        branch: String::from("pilot/7-add-x"),
        worktree: root.join("pilot").join("worktrees").join("issue-7"),
        retry: false,
        chat_title: String::from("Pilot #7: Add x"),
    })
}

/// A stand-in for `gh` in `dir`. It appends its arguments to `dir/log` and answers with `arms`,
/// the arms of a shell `case` over its first two arguments.
#[cfg(unix)]
pub(crate) fn fake_gh(
    dir: &Path,
    arms: &str,
) -> Result<creso_github::GhCli, Box<dyn std::error::Error>> {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;

    let binary = dir.join("gh");
    let script = format!(
        "#!/bin/sh\necho \"$*\" | head -1 >> '{}'\ncase \"$1 $2\" in\n{arms}\nesac\n",
        dir.join("log").display()
    );
    // Written under another name: a file still open for writing cannot be started.
    let draft = dir.join("gh.draft");
    fs::write(&draft, script)?;
    fs::set_permissions(&draft, fs::Permissions::from_mode(0o755))?;
    fs::rename(&draft, &binary)?;
    Ok(creso_github::GhCli::new(binary, Some(dir.to_path_buf())))
}

fn fresh() -> Prepared {
    Prepared {
        branch: String::from("pilot/7-add-x"),
        continues: false,
    }
}

fn continued() -> Prepared {
    Prepared {
        continues: true,
        ..fresh()
    }
}

/// Another run merges into `main` on the remote.
fn advance_main(root: &Path) -> Result<String, Box<dyn std::error::Error>> {
    let other = root.join("other");
    git(root, &["clone", "--quiet", "origin.git", "other"])?;
    git(
        &other,
        &["commit", "--quiet", "--allow-empty", "-m", "other run"],
    )?;
    git(&other, &["push", "--quiet", "origin", "HEAD:main"])?;
    git(&other, &["rev-parse", "HEAD"])
}

#[test]
fn a_new_issue_starts_from_the_base() -> TestResult {
    let root = tempfile::tempdir()?;
    let checkout = setup(root.path())?;
    assert_eq!(prepare_checkout(&checkout)?, fresh());
    let path = &checkout.worktree;
    assert_eq!(git(path, &["branch", "--show-current"])?, "pilot/7-add-x");
    Ok(())
}

#[test]
fn an_uncommitted_edit_survives_a_restart_between_stop_and_play() -> TestResult {
    let root = tempfile::tempdir()?;
    let checkout = setup(root.path())?;
    prepare_checkout(&checkout)?;
    let path = &checkout.worktree;
    std::fs::write(path.join("edit.txt"), "agent work\n")?;

    // Play after a restart: nothing was remembered, the issue looks new.
    assert_eq!(prepare_checkout(&checkout)?, continued());

    assert_eq!(
        std::fs::read_to_string(path.join("edit.txt"))?,
        "agent work\n"
    );
    Ok(())
}

#[test]
fn an_unpushed_commit_survives_a_restart_between_stop_and_play() -> TestResult {
    let root = tempfile::tempdir()?;
    let checkout = setup(root.path())?;
    prepare_checkout(&checkout)?;
    let path = &checkout.worktree;
    git(
        path,
        &["commit", "--quiet", "--allow-empty", "-m", "agent work"],
    )?;
    let tip = git(path, &["rev-parse", "HEAD"])?;
    advance_main(root.path())?;

    assert_eq!(prepare_checkout(&checkout)?, continued());

    assert_eq!(git(path, &["rev-parse", "HEAD"])?, tip);
    Ok(())
}

#[test]
fn a_kept_branch_without_its_worktree_is_continued() -> TestResult {
    let root = tempfile::tempdir()?;
    let checkout = setup(root.path())?;
    prepare_checkout(&checkout)?;
    let path = &checkout.worktree;
    git(
        path,
        &["commit", "--quiet", "--allow-empty", "-m", "agent work"],
    )?;
    let tip = git(path, &["rev-parse", "HEAD"])?;
    // The folder is gone, the local branch with the commit stays.
    GitRepo::discover(&checkout.project)?.remove_worktree(path)?;

    assert_eq!(prepare_checkout(&checkout)?, continued());

    assert_eq!(git(path, &["rev-parse", "HEAD"])?, tip);
    Ok(())
}

#[test]
fn a_leftover_worktree_without_work_is_replaced_from_the_latest_base() -> TestResult {
    let root = tempfile::tempdir()?;
    let checkout = setup(root.path())?;
    prepare_checkout(&checkout)?;
    let latest = advance_main(root.path())?;

    assert_eq!(prepare_checkout(&checkout)?, fresh());

    assert_eq!(git(&checkout.worktree, &["rev-parse", "HEAD"])?, latest);
    Ok(())
}

#[test]
fn a_leftover_branch_without_work_is_replaced() -> TestResult {
    let root = tempfile::tempdir()?;
    let checkout = setup(root.path())?;
    prepare_checkout(&checkout)?;
    GitRepo::discover(&checkout.project)?.remove_worktree(&checkout.worktree)?;
    let latest = advance_main(root.path())?;

    assert_eq!(prepare_checkout(&checkout)?, fresh());

    assert_eq!(git(&checkout.worktree, &["rev-parse", "HEAD"])?, latest);
    Ok(())
}

#[test]
fn a_retry_keeps_its_worktree_even_without_changes() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut checkout = setup(root.path())?;
    prepare_checkout(&checkout)?;
    checkout.retry = true;

    assert_eq!(prepare_checkout(&checkout)?, continued());
    Ok(())
}

#[test]
fn a_worktree_on_a_detached_head_is_continued() -> TestResult {
    let root = tempfile::tempdir()?;
    let checkout = setup(root.path())?;
    prepare_checkout(&checkout)?;
    // Stopped in the middle of a rebase: HEAD is detached, nothing else changed.
    git(&checkout.worktree, &["switch", "--quiet", "--detach"])?;

    assert_eq!(prepare_checkout(&checkout)?, continued());

    assert!(checkout.worktree.join(".git").exists());
    Ok(())
}

#[test]
fn a_stale_worktree_entry_does_not_block_a_fresh_start() -> TestResult {
    let root = tempfile::tempdir()?;
    let checkout = setup(root.path())?;
    prepare_checkout(&checkout)?;
    // The folder was deleted outside Git; Git still lists the worktree on the empty branch.
    std::fs::remove_dir_all(&checkout.worktree)?;

    assert_eq!(prepare_checkout(&checkout)?, fresh());
    Ok(())
}

#[test]
fn only_the_issue_branch_of_an_empty_worktree_is_deleted() -> TestResult {
    let root = tempfile::tempdir()?;
    let checkout = setup(root.path())?;
    prepare_checkout(&checkout)?;
    // The agent switched the worktree to a branch of the user's at the base.
    git(
        &checkout.project,
        &["branch", "--quiet", "user-branch", "origin/main"],
    )?;
    git(&checkout.worktree, &["switch", "--quiet", "user-branch"])?;

    assert_eq!(prepare_checkout(&checkout)?, fresh());

    assert!(git(&checkout.project, &["rev-parse", "--verify", "user-branch"]).is_ok());
    Ok(())
}
