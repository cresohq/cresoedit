//! Domain error types and VS Code / Cursor-compatible Git error classification.

use std::fmt;
use std::path::PathBuf;

use thiserror::Error;

/// Structured Git failure category parsed from `git` stdout/stderr.
///
/// Mirrors the built-in VS Code / Cursor Git extension error codes so UI layers
/// can display tailored modals, recovery actions, and automatic lock retries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GitErrorCode {
    /// Merge or pull produced unresolved conflict markers.
    Conflict,
    /// Applying or popping a stash produced conflicts.
    StashConflict,
    /// Cherry-picking produced conflicts.
    CherryPickConflict,
    /// Working tree or index has uncommitted changes blocking the operation.
    DirtyWorkTree,
    /// Checkout or merge would overwrite untracked or local files.
    LocalChangesOverwritten,
    /// Remote rejected a non-fast-forward push.
    PushRejected,
    /// Remote rejected a push because a file exceeded the size limit.
    PushRejectedFileTooLarge,
    /// Force-with-lease push was rejected because the remote ref moved.
    ForcePushWithLeaseRejected,
    /// Remote authentication failed or credentials are missing.
    AuthenticationFailed,
    /// Remote denied write/read permission.
    PermissionDenied,
    /// Network or remote host connection failure.
    RemoteConnectionError,
    /// Git `user.name` or `user.email` is not configured.
    NoUserNameConfigured,
    /// Current branch has no configured upstream tracking branch.
    NoUpstreamBranch,
    /// Deleting a branch failed because it is not fully merged.
    BranchNotFullyMerged,
    /// Fetching/pulling tags failed because a local tag diverges from remote.
    TagConflict,
    /// `.git/index.lock` or another Git lock file is currently held.
    RepositoryIsLocked,
    /// Ref update lock could not be acquired.
    CantLockRef,
    /// Rebase failed because multiple branches were targeted.
    CantRebaseMultipleBranches,
    /// Remote has refs that only differ in casing; the local case-insensitive
    /// filesystem (typical on macOS) cannot store all of them with the `files` ref backend.
    CaseInsensitiveRefConflict,
    /// Commit aborted because the message was empty.
    EmptyCommitMessage,
    /// Any other Git failure.
    Unknown,
}

impl GitErrorCode {
    /// Returns `true` when the failure is a transient Git lock error that should be retried.
    #[must_use]
    pub const fn is_retryable_lock(self) -> bool {
        matches!(
            self,
            Self::RepositoryIsLocked | Self::CantLockRef | Self::CantRebaseMultipleBranches
        )
    }
}

/// Classifies a failed `git` invocation into a [`GitErrorCode`].
#[must_use]
pub fn classify_git_error(subcommand: &str, stdout: &str, stderr: &str) -> GitErrorCode {
    let combined_lower = format!("{stdout}\n{stderr}").to_lowercase();

    if let Some(code) = classify_case_or_lock_error(stderr, &combined_lower) {
        return code;
    }

    if stdout.lines().any(|line| line.starts_with("CONFLICT ("))
        || stderr.lines().any(|line| line.starts_with("CONFLICT ("))
        || combined_lower.contains("automatic merge failed; fix conflicts")
        || combined_lower.contains("could not apply")
            && combined_lower.contains("resolve all conflicts")
    {
        return match subcommand {
            "stash" => GitErrorCode::StashConflict,
            "cherry-pick" => GitErrorCode::CherryPickConflict,
            _ => GitErrorCode::Conflict,
        };
    }

    if combined_lower.contains("would clobber existing tag") {
        return GitErrorCode::TagConflict;
    }

    if combined_lower.contains("please tell me who you are")
        || combined_lower.contains("unable to auto-detect email address")
        || combined_lower.contains("author identity unknown")
    {
        return GitErrorCode::NoUserNameConfigured;
    }

    if combined_lower.contains("authentication failed")
        || combined_lower.contains("could not read username")
        || combined_lower.contains("terminal prompts disabled")
    {
        return GitErrorCode::AuthenticationFailed;
    }

    if combined_lower.contains("permission denied")
        || (combined_lower.contains("permission to ") && combined_lower.contains(" denied"))
    {
        return GitErrorCode::PermissionDenied;
    }

    if combined_lower.contains("could not read from remote repository")
        || combined_lower.contains("could not resolve host")
        || combined_lower.contains("failed to connect")
        || combined_lower.contains("unable to access")
    {
        return GitErrorCode::RemoteConnectionError;
    }

    if combined_lower.contains("has no upstream branch") {
        return GitErrorCode::NoUpstreamBranch;
    }

    if combined_lower.contains("file size limit")
        || combined_lower.contains("exceeds github's file size limit")
        || combined_lower.contains("large files detected")
    {
        return GitErrorCode::PushRejectedFileTooLarge;
    }

    if combined_lower.contains("(stale info)")
        || combined_lower.contains("(remote ref updated since checkout)")
    {
        return GitErrorCode::ForcePushWithLeaseRejected;
    }

    if combined_lower.contains("! [rejected]")
        || combined_lower.contains("non-fast-forward")
        || combined_lower.contains("fetch first")
        || combined_lower.contains("failed to push some refs")
    {
        return GitErrorCode::PushRejected;
    }

    if combined_lower.contains("is not fully merged") {
        return GitErrorCode::BranchNotFullyMerged;
    }

    if combined_lower.contains("pulling is not possible because you have unmerged files")
        || combined_lower.contains("pull is not possible because you have unmerged files")
        || combined_lower.contains("cannot pull with rebase: you have unstaged changes")
        || combined_lower.contains("cannot pull with rebase: your index contains uncommitted")
        || combined_lower.contains("please commit your changes or stash them")
        || combined_lower.contains("please, commit your changes before you can merge")
        || combined_lower.contains("your local changes to the following files would be overwritten")
    {
        return GitErrorCode::DirtyWorkTree;
    }

    if combined_lower.contains("would be overwritten by merge")
        || combined_lower.contains("would be overwritten by checkout")
    {
        return GitErrorCode::LocalChangesOverwritten;
    }

    if combined_lower.contains("aborting commit due to empty commit message") {
        return GitErrorCode::EmptyCommitMessage;
    }

    GitErrorCode::Unknown
}

/// Prefers case-folding conflicts over secondary lock noise they often leave behind.
fn classify_case_or_lock_error(stderr: &str, combined_lower: &str) -> Option<GitErrorCode> {
    if combined_lower.contains("case-insensitive filesystem")
        || combined_lower.contains("references that only differ in casing")
    {
        return Some(GitErrorCode::CaseInsensitiveRefConflict);
    }

    if stderr.contains("index.lock")
        || combined_lower.contains("another git process seems to be running")
        || (combined_lower.contains("unable to create '") && combined_lower.contains(".lock'"))
    {
        return Some(GitErrorCode::RepositoryIsLocked);
    }

    if combined_lower.contains("cannot lock ref")
        || combined_lower.contains("unable to update local ref")
    {
        return Some(GitErrorCode::CantLockRef);
    }

    if combined_lower.contains("cannot rebase onto multiple branches") {
        return Some(GitErrorCode::CantRebaseMultipleBranches);
    }

    None
}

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
    #[error("{}", format_command_error(.subcommand, .stdout, .stderr))]
    CommandFailed {
        /// Primary Git subcommand executed.
        subcommand: String,
        /// Full Git argument vector for diagnostics.
        args: Vec<String>,
        /// Captured standard output.
        stdout: String,
        /// Captured standard error output.
        stderr: String,
        /// Classified error code for UI dialogs and retry logic.
        code: GitErrorCode,
    },
}

fn format_command_error(subcommand: &str, stdout: &str, stderr: &str) -> String {
    let detail = if stderr.trim().is_empty() {
        stdout.trim()
    } else {
        stderr.trim()
    };
    if detail.is_empty() {
        format!("git {subcommand} failed")
    } else {
        format!("git {subcommand} failed: {detail}")
    }
}

impl GitError {
    /// Creates a [`GitError::CommandFailed`] with automatic [`GitErrorCode`] classification.
    #[must_use]
    pub fn command_failed(
        args: &[&str],
        stdout: impl Into<String>,
        stderr: impl Into<String>,
    ) -> Self {
        let subcommand = args.first().copied().unwrap_or("git").to_owned();
        let stdout = stdout.into();
        let stderr = stderr.into();
        let code = classify_git_error(&subcommand, &stdout, &stderr);
        Self::CommandFailed {
            subcommand,
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            stdout,
            stderr,
            code,
        }
    }

    /// Creates a synthetic [`GitError::CommandFailed`] with an explicit error code and message.
    #[must_use]
    pub fn custom(subcommand: &str, message: impl Into<String>, code: GitErrorCode) -> Self {
        Self::CommandFailed {
            subcommand: subcommand.to_owned(),
            args: vec![subcommand.to_owned()],
            stdout: String::new(),
            stderr: message.into(),
            code,
        }
    }

    /// Returns the classified [`GitErrorCode`] for this error.
    #[must_use]
    pub const fn code(&self) -> GitErrorCode {
        match self {
            Self::EmptyCommitMessage => GitErrorCode::EmptyCommitMessage,
            Self::CommandFailed { code, .. } => *code,
            Self::NotARepository(_)
            | Self::InvalidBranchName(_)
            | Self::NothingToUndo
            | Self::CommitAlreadyPushed
            | Self::CommitAlreadyPushedAmend
            | Self::CannotDeleteCurrentBranch(_)
            | Self::OutsideRepository(_)
            | Self::Io(_) => GitErrorCode::Unknown,
        }
    }

    /// Returns `true` when this error is a transient Git lock failure.
    #[must_use]
    pub const fn is_retryable_lock(&self) -> bool {
        self.code().is_retryable_lock()
    }

    /// Formats the full Git command and captured output for the "Show Command Output" view.
    #[must_use]
    pub fn format_command_output(&self) -> Option<String> {
        let Self::CommandFailed {
            args,
            stdout,
            stderr,
            ..
        } = self
        else {
            return None;
        };
        let mut out = String::new();
        if !args.is_empty() {
            let _ = fmt::Write::write_fmt(&mut out, format_args!("> git {}\n", args.join(" ")));
        }
        if !stdout.trim().is_empty() {
            out.push_str(stdout.trim_end());
            out.push('\n');
        }
        if !stderr.trim().is_empty() {
            out.push_str(stderr.trim_end());
            out.push('\n');
        }
        if out.trim().is_empty() {
            None
        } else {
            Some(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{GitError, GitErrorCode, classify_git_error};

    #[test]
    fn classifies_common_git_errors() {
        assert_eq!(
            classify_git_error(
                "pull",
                "Auto-merging a.txt\nCONFLICT (content): Merge conflict in a.txt\nAutomatic merge failed; fix conflicts and then commit the result.",
                ""
            ),
            GitErrorCode::Conflict
        );
        assert_eq!(
            classify_git_error("stash", "CONFLICT (content): Merge conflict in a.txt", ""),
            GitErrorCode::StashConflict
        );
        assert_eq!(
            classify_git_error(
                "push",
                "",
                "To github.com:org/repo.git\n ! [rejected] main -> main (non-fast-forward)\nerror: failed to push some refs"
            ),
            GitErrorCode::PushRejected
        );
        assert_eq!(
            classify_git_error("push", "", " ! [rejected] main -> main (stale info)"),
            GitErrorCode::ForcePushWithLeaseRejected
        );
        assert_eq!(
            classify_git_error(
                "pull",
                "",
                "error: Your local changes to the following files would be overwritten by merge:\n\tsrc/main.rs\nPlease commit your changes or stash them before you merge."
            ),
            GitErrorCode::DirtyWorkTree
        );
        assert_eq!(
            classify_git_error(
                "commit",
                "",
                "fatal: Unable to create '/repo/.git/index.lock': File exists."
            ),
            GitErrorCode::RepositoryIsLocked
        );
        assert_eq!(
            classify_git_error(
                "fetch",
                "",
                "error: cannot lock ref 'refs/remotes/origin/main': is at abc"
            ),
            GitErrorCode::CantLockRef
        );
        assert_eq!(
            classify_git_error(
                "push",
                "",
                "fatal: Authentication failed for 'https://github.com/org/repo.git/'"
            ),
            GitErrorCode::AuthenticationFailed
        );
        assert_eq!(
            classify_git_error(
                "commit",
                "",
                "Author identity unknown\n*** Please tell me who you are."
            ),
            GitErrorCode::NoUserNameConfigured
        );
        assert_eq!(
            classify_git_error(
                "pull",
                "",
                " ! [rejected] v1.0 -> v1.0 (would clobber existing tag)"
            ),
            GitErrorCode::TagConflict
        );
        assert_eq!(
            classify_git_error(
                "push",
                "",
                "fatal: The current branch feat has no upstream branch."
            ),
            GitErrorCode::NoUpstreamBranch
        );
        assert_eq!(
            classify_git_error(
                "fetch",
                "",
                "error: You're on a case-insensitive filesystem, and the remote you are\n\
                 trying to fetch from has references that only differ in casing.\n\
                 error: cannot lock ref 'refs/remotes/origin/hotfix/x': Unable to create \
                 '/repo/.git/refs/remotes/origin/hotfix/x.lock': File exists.\n\n\
                 Another git process seems to be running in this repository, or the lock file may be stale"
            ),
            GitErrorCode::CaseInsensitiveRefConflict
        );
    }

    #[test]
    fn formats_command_output_for_diagnostics() {
        let err = GitError::command_failed(
            &["pull", "--tags", "origin", "main"],
            "CONFLICT (content): Merge conflict in foo.rs",
            "Automatic merge failed",
        );
        assert_eq!(err.code(), GitErrorCode::Conflict);
        let formatted = err.format_command_output().unwrap_or_default();
        assert!(formatted.contains("> git pull --tags origin main"));
        assert!(formatted.contains("CONFLICT (content)"));
        assert!(formatted.contains("Automatic merge failed"));
    }

    #[test]
    fn identifies_retryable_lock_codes() {
        assert!(GitErrorCode::RepositoryIsLocked.is_retryable_lock());
        assert!(GitErrorCode::CantLockRef.is_retryable_lock());
        assert!(GitErrorCode::CantRebaseMultipleBranches.is_retryable_lock());
        assert!(!GitErrorCode::Conflict.is_retryable_lock());
        assert!(!GitErrorCode::PushRejected.is_retryable_lock());
        assert!(!GitErrorCode::CaseInsensitiveRefConflict.is_retryable_lock());
    }
}
