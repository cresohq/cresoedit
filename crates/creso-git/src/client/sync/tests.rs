use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::tempdir;

use super::GitRepo;
use crate::PullOptions;

fn git(dir: &Path, args: &[&str]) -> Result<(), Box<dyn Error>> {
    let status = Command::new("git").arg("-C").arg(dir).args(args).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("git {args:?} failed").into())
    }
}

#[test]
fn pull_with_tags_falls_back_when_a_local_tag_diverges() -> Result<(), Box<dyn Error>> {
    let remote = tempdir()?;
    let local = tempdir()?;
    let other = tempdir()?;
    let remote_path = remote.path().to_str().ok_or("remote path is not UTF-8")?;
    let other_path = other.path().to_str().ok_or("clone path is not UTF-8")?;

    git(remote.path(), &["init", "--bare", "-b", "main"])?;
    git(local.path(), &["init", "-b", "main"])?;
    git(local.path(), &["remote", "add", "origin", remote_path])?;
    let repo = GitRepo::discover(local.path())?;
    repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    fs::write(local.path().join("a.txt"), "a\n")?;
    git(local.path(), &["add", "-A"])?;
    git(local.path(), &["commit", "-m", "first"])?;
    git(local.path(), &["tag", "v1"])?;
    git(local.path(), &["push", "-u", "origin", "main", "--tags"])?;

    // The remote tag moves to a newer commit; the local `v1` stays behind.
    git(local.path(), &["clone", remote_path, other_path])?;
    git(other.path(), &["config", "user.name", "Creso Test"])?;
    git(
        other.path(),
        &["config", "user.email", "test@cresoedit.dev"],
    )?;
    fs::write(other.path().join("b.txt"), "b\n")?;
    git(other.path(), &["add", "-A"])?;
    git(other.path(), &["commit", "-m", "second"])?;
    git(other.path(), &["tag", "-f", "v1"])?;
    git(other.path(), &["push", "origin", "main"])?;
    git(other.path(), &["push", "--force", "origin", "v1"])?;

    repo.pull_with_options(&PullOptions {
        tags: true,
        rebase: Some(false),
        ..PullOptions::default()
    })?;
    assert!(local.path().join("b.txt").exists());
    Ok(())
}
