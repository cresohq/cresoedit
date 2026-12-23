use std::error::Error;

use tempfile::tempdir;

use super::GitRepo;
use crate::GitError;

#[test]
fn a_missing_repository_is_not_a_failed_look() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let plain = GitRepo::discover(dir.path());
    assert!(
        matches!(plain, Err(GitError::NotARepository(_))),
        "{plain:?}"
    );
    let gone = GitRepo::discover(&dir.path().join("gone"));
    assert!(
        matches!(gone, Err(GitError::CommandFailed { .. })),
        "{gone:?}"
    );
    let init = std::process::Command::new("git")
        .arg("init")
        .current_dir(dir.path())
        .output()?;
    assert!(init.status.success(), "{init:?}");
    let git_dir = GitRepo::discover(&dir.path().join(".git"));
    assert!(
        matches!(git_dir, Err(GitError::NotARepository(_))),
        "{git_dir:?}"
    );
    Ok(())
}
