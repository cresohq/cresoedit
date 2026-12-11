//! Shorthands for unit tests that drive [`GitRepo`] through the options-based API the app uses.

use super::GitRepo;
use crate::{CommitOptions, GitError, StashOptions};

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
