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
            tr!("dialogs.shared.git_error"),
            concise_error_summary(err),
        );
    };
    (kind, title, message.to_owned())
}

fn static_error_copy(code: GitErrorCode) -> Option<(GitDialogKind, &'static str, &'static str)> {
    use GitDialogKind::{Error, Info, Warning};
    Some(match code {
        GitErrorCode::DirtyWorkTree => (
            Error,
            tr!("dialogs.error_copy.git_working_tree_not_clean"),
            tr!("dialogs.error_copy.please_clean_your_repository_working"),
        ),
        GitErrorCode::PushRejected => (
            Error,
            tr!("dialogs.error_copy.git_push_rejected"),
            tr!("dialogs.error_copy.cant_push_refs_to_remote_try"),
        ),
        GitErrorCode::ForcePushWithLeaseRejected => (
            Error,
            tr!("dialogs.error_copy.git_force_push_rejected"),
            tr!("dialogs.error_copy.cant_force_push_refs_to_remote"),
        ),
        GitErrorCode::PushRejectedFileTooLarge => (
            Error,
            tr!("dialogs.error_copy.git_file_exceeds_size_limit"),
            tr!("dialogs.error_copy.cant_push_refs_to_remote_because"),
        ),
        GitErrorCode::Conflict => (
            Warning,
            tr!("dialogs.error_copy.git_merge_conflicts"),
            tr!("dialogs.error_copy.there_are_merge_conflicts_please"),
        ),
        GitErrorCode::StashConflict => (
            Warning,
            tr!("dialogs.error_copy.git_stash_conflicts"),
            tr!("dialogs.error_copy.there_are_merge_conflicts_while"),
        ),
        GitErrorCode::CherryPickConflict => (
            Warning,
            tr!("dialogs.error_copy.git_cherry_pick_conflicts"),
            tr!("dialogs.error_copy.there_were_merge_conflicts_while"),
        ),
        GitErrorCode::AuthenticationFailed => (
            Error,
            tr!("dialogs.error_copy.git_authentication_failed"),
            tr!("dialogs.error_copy.failed_to_authenticate_to_the_git"),
        ),
        GitErrorCode::PermissionDenied => (
            Error,
            tr!("dialogs.error_copy.git_permission_denied"),
            tr!("dialogs.error_copy.permission_denied_by_the_remote"),
        ),
        GitErrorCode::RemoteConnectionError => (
            Error,
            tr!("dialogs.error_copy.git_remote_connection_error"),
            tr!("dialogs.error_copy.could_not_read_from_the_remote"),
        ),
        GitErrorCode::NoUserNameConfigured => (
            Error,
            tr!("dialogs.error_copy.git_author_identity_missing"),
            tr!("dialogs.error_copy.make_sure_you_configure_your_user"),
        ),
        GitErrorCode::NoUpstreamBranch => (
            Error,
            tr!("dialogs.error_copy.git_no_upstream_branch"),
            tr!("dialogs.error_copy.the_current_branch_has_no_upstream"),
        ),
        GitErrorCode::TagConflict => (
            Error,
            tr!("dialogs.error_copy.git_tag_conflict"),
            tr!("dialogs.error_copy.pulling_failed_because_a_local_tag"),
        ),
        GitErrorCode::BranchNotFullyMerged => (
            Warning,
            tr!("dialogs.error_copy.git_branch_not_fully_merged"),
            tr!("dialogs.error_copy.this_branch_is_not_fully_merged"),
        ),
        GitErrorCode::LocalChangesOverwritten => (
            Error,
            tr!("dialogs.error_copy.git_local_files_would_be_overwritten"),
            tr!("dialogs.error_copy.local_or_untracked_files_would_be"),
        ),
        GitErrorCode::EmptyCommitMessage => (
            Info,
            tr!("dialogs.error_copy.git_empty_commit_message"),
            tr!("dialogs.error_copy.commit_operation_was_cancelled_due_to"),
        ),
        GitErrorCode::CaseInsensitiveRefConflict => (
            Warning,
            tr!("dialogs.error_copy.git_conflicting_branch_names"),
            tr!("dialogs.error_copy.the_remote_has_branches_that_differ"),
        ),
        GitErrorCode::NetworkTimeout => (
            Error,
            tr!("dialogs.error_copy.git_no_progress"),
            tr!("dialogs.error_copy.git_stopped_the_operation_because_it"),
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
            GitDialogButton::primary(
                tr!("dialogs.error_copy.pull_push_sync"),
                GitDialogAction::RunSyncNow,
            ),
            GitDialogButton::secondary(tr!("common.close"), GitDialogAction::Dismiss),
        ],
        GitErrorCode::DirtyWorkTree
        | GitErrorCode::Conflict
        | GitErrorCode::StashConflict
        | GitErrorCode::CherryPickConflict
        | GitErrorCode::LocalChangesOverwritten => vec![
            GitDialogButton::primary(
                tr!("dialogs.error_copy.show_changes"),
                GitDialogAction::ShowGitChanges,
            ),
            GitDialogButton::secondary(tr!("common.close"), GitDialogAction::Dismiss),
        ],
        GitErrorCode::NoUserNameConfigured => vec![
            GitDialogButton::primary(
                tr!("dialogs.error_copy.select_git_profile"),
                GitDialogAction::OpenGitProfilePicker,
            ),
            GitDialogButton::secondary(tr!("common.close"), GitDialogAction::Dismiss),
        ],
        _ => vec![GitDialogButton::primary(
            tr!("common.close"),
            GitDialogAction::Dismiss,
        )],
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
        tr!("dialogs.error_copy.git", cleaned)
    }
}
