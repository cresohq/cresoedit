use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;

use creso_git::{GitRepo, HunkApplyMode};
use tempfile::{TempDir, tempdir};

fn git(root: &Path, args: &[&str]) -> Result<String, Box<dyn Error>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()?;
    if !output.status.success() {
        return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&output.stderr)).into());
    }
    Ok(String::from_utf8(output.stdout)?.trim_end().to_owned())
}

fn repository() -> Result<(TempDir, GitRepo), Box<dyn Error>> {
    let dir = tempdir()?;
    git(dir.path(), &["init", "-b", "main"])?;
    let repo = GitRepo::discover(dir.path())?;
    repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    git(repo.root(), &["config", "commit.gpgsign", "false"])?;
    Ok((dir, repo))
}

fn commit_file(repo: &GitRepo, text: &str) -> Result<(), Box<dyn Error>> {
    fs::write(repo.root().join("note.txt"), text)?;
    repo.stage_file("note.txt")?;
    repo.commit(text.trim())?;
    Ok(())
}

#[test]
fn checkout_and_merge_refuse_to_replace_local_edits() -> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    commit_file(&repo, "base\n")?;
    repo.create_and_switch_branch("incoming")?;
    commit_file(&repo, "incoming\n")?;
    repo.switch_branch("main")?;
    let base = git(repo.root(), &["rev-parse", "HEAD"])?;

    fs::write(repo.root().join("note.txt"), "local\n")?;
    assert!(repo.switch_branch("incoming").is_err());
    git(repo.root(), &["config", "merge.autostash", "true"])?;
    assert!(repo.merge_into_branch("incoming", "incoming").is_err());
    assert!(repo.merge_into_branch("incoming", "main").is_err());
    assert_eq!(repo.status()?.branch, "main");
    assert_eq!(git(repo.root(), &["rev-parse", "HEAD"])?, base);
    assert_eq!(fs::read_to_string(repo.root().join("note.txt"))?, "local\n");

    commit_file(&repo, "local\n")?;
    assert!(repo.merge_into_branch("incoming", "main").is_err());
    assert!(repo.status()?.in_merge);
    assert_eq!(repo.status()?.conflicted.len(), 1);
    assert_eq!(git(repo.root(), &["show", ":2:note.txt"])?, "local");
    assert_eq!(git(repo.root(), &["show", ":3:note.txt"])?, "incoming");
    repo.abort_merge()?;
    assert_eq!(fs::read_to_string(repo.root().join("note.txt"))?, "local\n");
    Ok(())
}

#[test]
fn sync_preserves_local_files_and_does_not_push_after_a_failed_merge() -> Result<(), Box<dyn Error>>
{
    let (_dir, repo) = repository()?;
    let root = repo.root();
    fs::write(root.join(".gitignore"), "settings.local\n")?;
    repo.stage_file(".gitignore")?;
    commit_file(&repo, "base\n")?;
    let remote = tempdir()?;
    git(remote.path(), &["init", "--bare", "-b", "main"])?;
    let remote_path = remote.path().to_str().ok_or("invalid remote path")?;
    git(root, &["remote", "add", "origin", remote_path])?;
    repo.publish(None)?;
    let clone = tempdir()?;
    let clone_path = clone.path().to_str().ok_or("invalid clone path")?;
    git(root, &["clone", remote_path, clone_path])?;
    let upstream = GitRepo::discover(clone.path())?;
    upstream.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    git(upstream.root(), &["config", "commit.gpgsign", "false"])?;
    fs::write(
        upstream.root().join("settings.local"),
        "upstream settings\n",
    )?;
    git(upstream.root(), &["add", "-f", "settings.local"])?;
    commit_file(&upstream, "upstream\n")?;
    upstream.push()?;
    let remote_head = git(remote.path(), &["rev-parse", "HEAD"])?;

    let original_head = git(root, &["rev-parse", "HEAD"])?;
    git(root, &["branch", "different-branch"])?;
    assert!(repo.sync_branch("different-branch").is_err());
    assert_eq!(git(root, &["rev-parse", "HEAD"])?, original_head);

    fs::write(root.join("note.txt"), "local edits\n")?;
    fs::write(root.join("settings.local"), "local settings\n")?;
    assert!(repo.sync().is_err());
    assert_eq!(fs::read_to_string(root.join("note.txt"))?, "local edits\n");
    repo.discard_file("note.txt", false)?;
    assert!(repo.sync().is_err());
    assert_eq!(
        fs::read_to_string(root.join("settings.local"))?,
        "local settings\n"
    );
    assert_eq!(git(remote.path(), &["rev-parse", "HEAD"])?, remote_head);
    assert!(!repo.status()?.in_merge);

    fs::remove_file(root.join("settings.local"))?;
    repo.sync_branch("main")?;
    assert_eq!(git(root, &["rev-parse", "HEAD"])?, remote_head);
    Ok(())
}

#[test]
fn discard_uses_the_index_and_treats_paths_literally() -> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    for path in ["one*.txt", "one-other.txt"] {
        fs::write(root.join(path), "base\n")?;
    }
    repo.stage_all()?;
    repo.commit("base")?;
    fs::write(root.join("one*.txt"), "staged\n")?;
    git(root, &["--literal-pathspecs", "add", "--", "one*.txt"])?;
    fs::write(root.join("one*.txt"), "unstaged\n")?;
    fs::write(root.join("one-other.txt"), "unrelated edit\n")?;
    repo.discard_file("one*.txt", true)?;
    assert_eq!(fs::read_to_string(root.join("one*.txt"))?, "unstaged\n");
    repo.discard_file("one*.txt", false)?;
    assert_eq!(fs::read_to_string(root.join("one*.txt"))?, "staged\n");
    assert_eq!(
        fs::read_to_string(root.join("one-other.txt"))?,
        "unrelated edit\n"
    );
    assert_eq!(git(root, &["show", ":one*.txt"])?, "staged");
    assert!(repo.discard_file(".", true).is_err());
    assert!(repo.discard_file("../outside.txt", true).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn discarding_a_symlink_removes_only_the_link() -> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    commit_file(&repo, "target\n")?;
    let root = repo.root();
    std::os::unix::fs::symlink("note.txt", root.join("link"))?;
    std::os::unix::fs::symlink("missing.txt", root.join("dangling"))?;
    repo.discard_file("link", true)?;
    repo.discard_file("dangling", true)?;
    assert!(fs::symlink_metadata(root.join("link")).is_err());
    assert!(fs::symlink_metadata(root.join("dangling")).is_err());
    assert_eq!(fs::read_to_string(root.join("note.txt"))?, "target\n");
    Ok(())
}

#[test]
fn stale_hunk_leaves_index_and_worktree_intact() -> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    commit_file(&repo, "base\ncontext\n")?;
    let path = repo.root().join("note.txt");
    fs::write(&path, "first edit\ncontext\n")?;
    let diff = repo.diff_file("note.txt", false, false)?;
    let hunks = GitRepo::parse_diff_hunks(&diff);
    let hunk = hunks.first().ok_or("missing hunk")?;
    fs::write(&path, "new edit\ncontext\n")?;
    assert!(
        repo.apply_hunk("note.txt", hunk, HunkApplyMode::Discard)
            .is_err()
    );
    assert_eq!(fs::read_to_string(&path)?, "new edit\ncontext\n");

    repo.stage_file("note.txt")?;
    assert!(
        repo.apply_hunk("note.txt", hunk, HunkApplyMode::Stage)
            .is_err()
    );
    assert!(
        repo.apply_hunk("note.txt", hunk, HunkApplyMode::Unstage)
            .is_err()
    );
    assert_eq!(
        git(repo.root(), &["show", ":note.txt"])?,
        "new edit\ncontext"
    );
    assert_eq!(fs::read_to_string(&path)?, "new edit\ncontext\n");
    Ok(())
}

#[test]
fn conflicting_stash_pop_keeps_the_stash_available() -> Result<(), Box<dyn Error>> {
    let (_dir, repo) = repository()?;
    commit_file(&repo, "base\n")?;
    fs::write(repo.root().join("note.txt"), "stashed\n")?;
    repo.stash_push(Some("work in progress"))?;
    let before = git(repo.root(), &["rev-parse", "refs/stash"])?;
    commit_file(&repo, "current\n")?;
    assert!(repo.stash_pop().is_err());
    assert_eq!(git(repo.root(), &["rev-parse", "refs/stash"])?, before);
    assert_eq!(repo.stash_list()?.len(), 1);
    assert_eq!(repo.status()?.conflicted.len(), 1);
    assert_eq!(git(repo.root(), &["show", ":2:note.txt"])?, "current");
    assert_eq!(git(repo.root(), &["show", ":3:note.txt"])?, "stashed");
    Ok(())
}
