use std::error::Error;
use std::process::Command;

use super::{
    GitRepo, HashSet, OPEN_PR_LIST_LIMIT, Path, RemoveWorktreeOutcome, fix_branch, fs,
    prune_fix_worktrees_in_dir, remove_fix_worktree_in_dir,
};

fn git(path: &Path, args: &[&str]) -> Result<(), Box<dyn Error>> {
    let output = Command::new("git").current_dir(path).args(args).output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    Ok(())
}

#[test]
fn cleanup_needs_individual_confirmation_and_respects_git_guards() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    git(root, &["init", "-b", "main"])?;
    git(root, &["config", "user.name", "Creso Test"])?;
    git(root, &["config", "user.email", "test@cresoedit.dev"])?;
    git(
        root,
        &["commit", "--no-gpg-sign", "--allow-empty", "-m", "init"],
    )?;
    let repo = GitRepo::discover(root)?;
    let dir = root.join("fixes");
    let first = dir.join("pr-1");
    let second = dir.join("pr-2");
    repo.add_worktree(&first, &fix_branch(1), "HEAD")?;
    repo.add_worktree(&second, &fix_branch(2), "HEAD")?;
    let idle = HashSet::new();
    prune_fix_worktrees_in_dir(root, &dir, &[99; OPEN_PR_LIST_LIMIT], &idle, |_| true);
    assert!(first.exists() && second.exists());
    prune_fix_worktrees_in_dir(root, &dir, &[], &idle, |number| number == 1);
    assert!(!first.exists() && second.exists());

    let remove = |active| remove_fix_worktree_in_dir(root, &dir, 2, active);
    let active = HashSet::from([second.join("src")]);
    assert_eq!(remove(&active), RemoveWorktreeOutcome::SkippedInUse);
    git(root, &["worktree", "lock", "fixes/pr-2"])?;
    assert_eq!(remove(&idle), RemoveWorktreeOutcome::RemoveFailed);
    assert!(second.exists());
    git(root, &["rev-parse", "--verify", "refs/heads/creso/pr-2"])?;
    git(root, &["worktree", "unlock", "fixes/pr-2"])?;
    let file = second.join("draft");
    fs::write(&file, "unfinished")?;
    assert_eq!(remove(&idle), RemoveWorktreeOutcome::SkippedDirty);
    assert_eq!(fs::read_to_string(file)?, "unfinished");
    Ok(())
}
