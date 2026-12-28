//! Shorthands for unit tests that drive [`GitRepo`] through the options-based API the app uses.

use std::error::Error;
use std::path::Path;
use std::process::Command;

use super::GitRepo;
use crate::{CommitOptions, GitError, StashOptions};

/// Runs `git` in `dir` for what a test prepares, with an identity for its commits.
pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<(), Box<dyn Error>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Creso Test",
            "-c",
            "user.email=test@cresoedit.dev",
        ])
        .args(args)
        .output()?;
    if !out.status.success() {
        return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&out.stderr)).into());
    }
    Ok(())
}

/// Commits the staged changes with `message`.
pub(crate) fn commit(repo: &GitRepo, message: &str) -> Result<String, GitError> {
    repo.commit_with_options(&CommitOptions {
        message: message.to_owned(),
        ..CommitOptions::default()
    })
}

/// Decodes Git output as UTF-8, replacing invalid bytes.
pub(crate) fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Stash options that keep untracked files and use `message`.
pub(crate) fn stash_options(message: &str) -> StashOptions {
    StashOptions {
        message: Some(message.to_owned()),
        ..StashOptions::default()
    }
}
