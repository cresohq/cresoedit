//! Domain error types for `creso-git`.

use std::path::PathBuf;

use thiserror::Error;

/// Errors returned by Git repository discovery, inspection, or mutation operations.
#[derive(Debug, Error)]
pub enum GitError {
    /// The given directory is not inside a Git working tree.
    #[error("not a git repository: {0}")]
    NotARepository(PathBuf),
    /// A commit message was empty or whitespace-only.
    #[error("commit message must not be empty")]
    EmptyCommitMessage,
    /// A branch name failed validation.
    #[error("invalid branch name: {0}")]
    InvalidBranchName(String),
    /// No commit exists to undo (empty / unborn repository).
    #[error("nothing to undo: repository has no commits yet")]
    NothingToUndo,
    /// Refused to soft-reset a commit that is already published upstream.
    #[error("cannot undo: last commit is already pushed to the remote")]
    CommitAlreadyPushed,
    /// Refused to amend a commit that is already published upstream.
    #[error("cannot amend: last commit is already pushed to the remote")]
    CommitAlreadyPushedAmend,
    /// Refused to delete the currently checked-out branch.
    #[error("cannot delete the current branch: {0}")]
    CannotDeleteCurrentBranch(String),
    /// Refused to touch a path that escapes the repository root.
    #[error("path escapes repository root: {0}")]
    OutsideRepository(PathBuf),
    /// Executing the `git` binary failed at the OS level.
    #[error("failed to execute git: {0}")]
    Io(#[from] std::io::Error),
    /// The `git` command returned a non-zero exit status.
    #[error("git {subcommand} failed: {stderr}")]
    CommandFailed {
        /// Primary Git subcommand executed.
        subcommand: String,
        /// Captured standard error output.
        stderr: String,
    },
}
