//! Maps typed [`GitError`] codes to dialog titles, messages, and recovery buttons.

use creso_git::{GitError, GitErrorCode};

use super::{GitDialogAction, GitDialogButton, GitDialogKind};

pub(super) fn error_dialog_copy(
    code: GitErrorCode,
    err: &GitError,
) -> (GitDialogKind, &'static str, String) {
    let Some((kind, title, message)) = static_error_copy(code) else {
        return (
            GitDialogKind::Error,
            "Git Error",
            concise_error_summary(err),
        );
    };
    (kind, title, message.to_owned())
}

const fn static_error_copy(
    code: GitErrorCode,
) -> Option<(GitDialogKind, &'static str, &'static str)> {
    use GitDialogKind::{Error, Info, Warning};
    Some(match code {
        GitErrorCode::DirtyWorkTree => (
            Error,
            "Git: Working Tree Not Clean",
            "Please clean your repository working tree before continuing.",
        ),
        GitErrorCode::PushRejected => (
            Error,
            "Git: Push Rejected",
            "Can't push refs to remote. Try running \"Pull\" first to integrate your changes.",
        ),
        GitErrorCode::ForcePushWithLeaseRejected => (
            Error,
            "Git: Force Push Rejected",
            "Can't force push refs to remote. The tip of the remote-tracking branch has been updated since the last fetch. Pull the latest changes first.",
        ),
        GitErrorCode::PushRejectedFileTooLarge => (
            Error,
            "Git: File Exceeds Size Limit",
            "Can't push refs to remote because a file exceeds the remote's file size limit. Track large files with Git LFS or remove them from commit history.",
        ),
        GitErrorCode::Conflict => (
            Warning,
            "Git: Merge Conflicts",
            "There are merge conflicts. Please resolve them before committing your changes.",
        ),
        GitErrorCode::StashConflict => (
            Warning,
            "Git: Stash Conflicts",
            "There are merge conflicts while applying the stash. Please resolve them before committing your changes.",
        ),
        GitErrorCode::CherryPickConflict => (
            Warning,
            "Git: Cherry-Pick Conflicts",
            "There were merge conflicts while cherry-picking the changes. Resolve them before committing.",
        ),
        GitErrorCode::AuthenticationFailed => (
            Error,
            "Git: Authentication Failed",
            "Failed to authenticate to the Git remote. Verify your credentials or SSH key.",
        ),
        GitErrorCode::PermissionDenied => (
            Error,
            "Git: Permission Denied",
            "Permission denied by the remote repository. Check your SSH key or repository permissions.",
        ),
        GitErrorCode::RemoteConnectionError => (
            Error,
            "Git: Remote Connection Error",
            "Could not read from the remote repository. Check your network connection and remote URL.",
        ),
        GitErrorCode::NoUserNameConfigured => (
            Error,
            "Git: Author Identity Missing",
            "Make sure you configure your \"user.name\" and \"user.email\" in Git.",
        ),
        GitErrorCode::NoUpstreamBranch => (
            Error,
            "Git: No Upstream Branch",
            "The current branch has no upstream branch configured. Publish the branch first.",
        ),
        GitErrorCode::TagConflict => (
            Error,
            "Git: Tag Conflict",
            "Pulling failed because a local tag conflicts with a tag on the remote repository.",
        ),
        GitErrorCode::BranchNotFullyMerged => (
            Warning,
            "Git: Branch Not Fully Merged",
            "This branch is not fully merged yet and could not be deleted safely.",
        ),
        GitErrorCode::LocalChangesOverwritten => (
            Error,
            "Git: Local Files Would Be Overwritten",
            "Local or untracked files would be overwritten by this operation. Commit, stash, or remove them first.",
        ),
        GitErrorCode::EmptyCommitMessage => (
            Info,
            "Git: Empty Commit Message",
            "Commit operation was cancelled due to an empty commit message.",
        ),
        GitErrorCode::CaseInsensitiveRefConflict => (
            Warning,
            "Git: Conflicting Branch Names",
            "The remote has branches that differ only by letter casing. On this case-insensitive disk, Git cannot store all of them. Rename or delete the duplicate remote branches, or migrate the repository to the reftable ref format.",
        ),
        GitErrorCode::NetworkTimeout => (
            Error,
            "Git: No Progress",
            "Git stopped the operation because it made no progress for too long. Check your network connection, VPN, or SSH setup, and any Git hooks that run during it, then try again.",
        ),
        GitErrorCode::RepositoryIsLocked
        | GitErrorCode::CantLockRef
        | GitErrorCode::CantRebaseMultipleBranches
        | GitErrorCode::Cancelled
        | GitErrorCode::Unknown => return None,
    })
}

pub(super) fn error_dialog_buttons(code: GitErrorCode) -> Vec<GitDialogButton> {
    match code {
        GitErrorCode::PushRejected => vec![
            GitDialogButton::primary("Pull & Push (Sync)", GitDialogAction::RunSyncNow),
            GitDialogButton::secondary("Close", GitDialogAction::Dismiss),
        ],
        GitErrorCode::DirtyWorkTree
        | GitErrorCode::Conflict
        | GitErrorCode::StashConflict
        | GitErrorCode::CherryPickConflict
        | GitErrorCode::LocalChangesOverwritten => vec![
            GitDialogButton::primary("Show Changes", GitDialogAction::ShowGitChanges),
            GitDialogButton::secondary("Close", GitDialogAction::Dismiss),
        ],
        GitErrorCode::NoUserNameConfigured => vec![
            GitDialogButton::primary("Select Git Profile", GitDialogAction::OpenGitProfilePicker),
            GitDialogButton::secondary("Close", GitDialogAction::Dismiss),
        ],
        _ => vec![GitDialogButton::primary("Close", GitDialogAction::Dismiss)],
    }
}

fn concise_error_summary(err: &GitError) -> String {
    let raw = match err {
        GitError::CommandFailed { stderr, stdout, .. } => {
            if stderr.trim().is_empty() {
                stdout.as_str()
            } else {
                stderr.as_str()
            }
        }
        _ => return err.to_string(),
    };
    let first_line = raw
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("> husky"))
        .unwrap_or("");
    let cleaned = first_line
        .strip_prefix("error: ")
        .or_else(|| first_line.strip_prefix("fatal: "))
        .unwrap_or(first_line);
    if cleaned.is_empty() {
        err.to_string()
    } else {
        format!("Git: {cleaned}")
    }
}
