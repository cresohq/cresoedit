#![expect(
    clippy::disallowed_methods,
    reason = "tests set up throwaway Git repositories synchronously"
)]

use std::path::Path;
use std::process::Command;

use creso_git::GitRepo;
use creso_pilot::{PilotStore, PilotWorktree};

use super::Restore;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn git(dir: &Path, args: &[&str]) -> TestResult {
    let status = Command::new("git")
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
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("git {args:?} failed").into())
    }
}

/// A project cloned from a bare `origin` with one commit on `main`.
fn project_with_origin(root: &Path) -> Result<std::path::PathBuf, Box<dyn std::error::Error>> {
    git(root, &["init", "--quiet", "--bare", "origin.git"])?;
    git(root, &["clone", "--quiet", "origin.git", "project"])?;
    let project = root.join("project");
    git(
        &project,
        &["commit", "--quiet", "--allow-empty", "-m", "start"],
    )?;
    git(&project, &["push", "--quiet", "origin", "HEAD:main"])?;
    Ok(project)
}

fn restore_for(root: &Path, project: &Path, title: &str) -> Restore {
    Restore {
        project: project.to_path_buf(),
        store: PilotStore::in_base(&root.join("pilot"), project),
        chat_title: title.to_owned(),
        gh: None,
    }
}

fn current_branch(path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    Ok(GitRepo::discover(path)?.status()?.branch)
}

#[test]
fn removed_issue_worktree_is_recreated_from_the_base() -> TestResult {
    let root = tempfile::tempdir()?;
    let project = project_with_origin(root.path())?;
    let restore = restore_for(root.path(), &project, "Pilot #7: Add x");
    let path = restore.store.worktrees_dir().join("issue-7");

    restore.run(PilotWorktree::Issue(7), &path)?;

    assert!(path.is_dir());
    assert_eq!(current_branch(&path)?, "pilot/7-add-x");
    Ok(())
}

#[test]
fn pushed_issue_branch_is_checked_out_again() -> TestResult {
    let root = tempfile::tempdir()?;
    let project = project_with_origin(root.path())?;
    let restore = restore_for(root.path(), &project, "Pilot #7: Add x");
    let path = restore.store.worktrees_dir().join("issue-7");
    // A run that pushed its branch, then was cleaned up (worktree and local branch gone).
    git(&project, &["switch", "--quiet", "-c", "pilot/7-add-x"])?;
    git(
        &project,
        &["commit", "--quiet", "--allow-empty", "-m", "work"],
    )?;
    git(&project, &["push", "--quiet", "origin", "pilot/7-add-x"])?;
    git(&project, &["switch", "--quiet", "main"])?;
    git(&project, &["branch", "--quiet", "-D", "pilot/7-add-x"])?;

    restore.run(PilotWorktree::Issue(7), &path)?;

    assert_eq!(current_branch(&path)?, "pilot/7-add-x");
    let log = GitRepo::discover(&path)?.commits_ahead_of("origin/main")?;
    assert_eq!(log, 1, "the pushed work is checked out");
    Ok(())
}

#[test]
fn folder_deleted_without_git_is_recreated() -> TestResult {
    let root = tempfile::tempdir()?;
    let project = project_with_origin(root.path())?;
    let restore = restore_for(root.path(), &project, "Pilot #7: Add x");
    let path = restore.store.worktrees_dir().join("issue-7");
    restore.run(PilotWorktree::Issue(7), &path)?;
    // Git still lists the worktree, but its folder is gone.
    std::fs::remove_dir_all(&path)?;

    restore.run(PilotWorktree::Issue(7), &path)?;

    assert!(path.is_dir());
    Ok(())
}
