use creso_core::PostCommitCommand;
use creso_git::GitError;

use super::{
    GitDialogAction, GitDialogKind, confirm_sync_dialog, dialog_for_git_error,
    dialog_for_git_message, smart_commit_dialog,
};

#[test]
fn maps_push_rejected_to_sync_recovery_dialog() {
    let err = GitError::command_failed(
        &["push", "origin", "main"],
        "",
        "! [rejected] main -> main (non-fast-forward)",
    );
    let dialog = dialog_for_git_error(&err);
    assert_eq!(dialog.kind, GitDialogKind::Error);
    assert!(dialog.message.contains("Pull"));
    assert!(dialog.command_output.is_some());
    assert!(
        dialog
            .buttons
            .iter()
            .any(|b| b.action == GitDialogAction::RunSyncNow)
    );
}

#[test]
fn maps_merge_conflict_to_warning_with_show_changes() {
    let err = GitError::command_failed(
        &["pull", "origin", "main"],
        "CONFLICT (content): Merge conflict in src/lib.rs",
        "",
    );
    let dialog = dialog_for_git_error(&err);
    assert_eq!(dialog.kind, GitDialogKind::Warning);
    assert!(
        dialog
            .buttons
            .iter()
            .any(|b| b.action == GitDialogAction::ShowGitChanges)
    );
}

#[test]
fn maps_missing_identity_to_profile_picker_action() {
    let err = GitError::command_failed(
        &["commit", "-m", "test"],
        "",
        "Author identity unknown\n*** Please tell me who you are.",
    );
    let dialog = dialog_for_git_error(&err);
    assert!(
        dialog
            .buttons
            .iter()
            .any(|b| b.action == GitDialogAction::OpenGitProfilePicker)
    );
}

#[test]
fn smart_commit_and_confirm_sync_dialogs_have_expected_actions() {
    let smart = smart_commit_dialog(String::from("feat: test"), PostCommitCommand::Sync);
    assert_eq!(smart.buttons.len(), 4);
    assert!(smart.buttons.iter().any(|b| matches!(
        &b.action,
        GitDialogAction::RunSmartCommit {
            save_always: true,
            post: PostCommitCommand::Sync,
            ..
        }
    )));

    let confirm = confirm_sync_dialog("origin/main", true);
    assert!(confirm.message.contains("origin/main"));
    assert!(confirm.message.contains("rebase"));
    assert!(confirm.buttons.iter().any(|b| matches!(
        b.action,
        GitDialogAction::ConfirmSync {
            rebase: true,
            dont_show_again: true
        }
    )));
}

#[test]
fn plain_message_errors_open_a_closable_error_dialog() {
    let dialog = dialog_for_git_message(String::from("Save open files before discarding."));
    assert_eq!(dialog.kind, GitDialogKind::Error);
    assert_eq!(dialog.message, "Save open files before discarding.");
    assert!(dialog.command_output.is_none());
    assert_eq!(dialog.buttons.len(), 1);
    assert!(
        dialog
            .buttons
            .iter()
            .all(|b| b.action == GitDialogAction::Dismiss)
    );
}
