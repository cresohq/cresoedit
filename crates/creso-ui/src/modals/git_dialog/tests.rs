use creso_core::PostCommitCommand;
use creso_git::GitError;

use super::{
    GitDialogAction, GitDialogKind, confirm_sync_dialog, dialog_for_git_error,
    dialog_for_git_message, empty_commit_dialog, rebased_branch_dialog, smart_commit_dialog,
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

#[test]
fn error_details_include_title_message_and_command_output() {
    let err = GitError::command_failed(
        &["push", "origin", "main"],
        "",
        "! [rejected] main -> main (non-fast-forward)",
    );
    let dialog = dialog_for_git_error(&err);
    let text = dialog.error_details_text();
    assert!(text.starts_with("Git: Push Rejected\n\nCan't push refs to remote."));
    assert!(text.contains("\n\nCommand output:\n> git push origin main\n"));
    assert!(text.ends_with("(non-fast-forward)"));
}

#[test]
fn error_details_without_output_are_title_and_message() {
    let dialog = dialog_for_git_message(String::from("Save open files before discarding."));
    assert_eq!(
        dialog.error_details_text(),
        "Git Error\n\nSave open files before discarding."
    );
}

#[test]
fn only_failure_dialogs_offer_copy_and_ask_agent() {
    let push = GitError::command_failed(&["push"], "", "! [rejected] main -> main (fetch first)");
    let conflict = GitError::command_failed(
        &["pull"],
        "CONFLICT (content): Merge conflict in src/lib.rs",
        "",
    );
    assert!(dialog_for_git_error(&push).offers_error_actions());
    assert!(dialog_for_git_error(&conflict).offers_error_actions());
    assert!(dialog_for_git_message(String::from("failed")).offers_error_actions());

    let post = PostCommitCommand::None;
    assert!(!smart_commit_dialog(String::from("m"), post).offers_error_actions());
    assert!(!confirm_sync_dialog("origin/main", false).offers_error_actions());
    assert!(!rebased_branch_dialog("main", false, None).offers_error_actions());
    assert!(!empty_commit_dialog(String::from("m"), post).offers_error_actions());
}
