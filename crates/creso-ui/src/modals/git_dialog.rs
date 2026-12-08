//! Cursor / VS Code-style Git error and confirmation modals.
//!
//! Translates typed [`GitError`] failures into clear, actionable dialogs with an
//! expandable full command output pane, and provides interactive prompts for
//! Smart Commit, Confirm Sync, Rebased Branch Warning, and Empty Commit.

use std::path::PathBuf;

use creso_core::PostCommitCommand;
use creso_git::{CommitOptions, GitError, GitErrorCode};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Sizable as _};
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use super::{ActiveModal, CresoWorkspace};
use crate::git_panel::{GitRemoteOperation, SidebarTab};

/// Visual severity of a Git dialog modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GitDialogKind {
    /// Failed Git command (red accent).
    Error,
    /// Conflict or confirmation requiring user attention (warning accent).
    Warning,
    /// Informational prompt such as empty commit confirmation.
    Info,
}

/// Action triggered when the user clicks a button inside [`GitDialogState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GitDialogAction {
    /// Close the modal without further action.
    Dismiss,
    /// Open the Git sidebar panel (and focus conflicts when present).
    ShowGitChanges,
    /// Open CresoEdit's Git Profile picker so the user can configure `user.name` / `user.email`.
    OpenGitProfilePicker,
    /// Immediately execute Sync (Pull then Push) after a rejected push.
    RunSyncNow,
    /// Proceed with Smart Commit (stage all changes and commit).
    RunSmartCommit {
        message: String,
        post: PostCommitCommand,
        save_always: bool,
    },
    /// Permanently disable Smart Commit prompts (`suggest_smart_commit = false`).
    DeclineSmartCommitNever,
    /// Proceed with confirmed Sync, optionally persisting `confirm_sync = false`.
    ConfirmSync { rebase: bool, dont_show_again: bool },
    /// Proceed with Pull/Sync after the rebased-branch warning.
    ProceedRebasedPull {
        is_sync: bool,
        rebase: Option<bool>,
        ignore_always: bool,
    },
    /// Create an empty commit (`git commit --allow-empty`).
    CreateEmptyCommit {
        message: String,
        post: PostCommitCommand,
    },
}

/// Single button displayed in the footer of a [`GitDialogState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GitDialogButton {
    pub(crate) label: String,
    pub(crate) primary: bool,
    pub(crate) action: GitDialogAction,
}

impl GitDialogButton {
    fn primary(label: impl Into<String>, action: GitDialogAction) -> Self {
        Self {
            label: label.into(),
            primary: true,
            action,
        }
    }

    fn secondary(label: impl Into<String>, action: GitDialogAction) -> Self {
        Self {
            label: label.into(),
            primary: false,
            action,
        }
    }
}

/// Full state of an active Git error or confirmation modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GitDialogState {
    pub(crate) kind: GitDialogKind,
    pub(crate) title: String,
    pub(crate) message: String,
    pub(crate) command_output: Option<String>,
    pub(crate) show_output: bool,
    pub(crate) buttons: Vec<GitDialogButton>,
    /// Target repository root (primary workspace repo when `None`).
    pub(crate) repo_root: Option<PathBuf>,
}

impl GitDialogState {
    #[must_use]
    pub(crate) fn with_repo_root(mut self, root: PathBuf) -> Self {
        self.repo_root = Some(root);
        self
    }
}

/// Builds a VS Code / Cursor-compatible error modal for any [`GitError`].
#[must_use]
pub(crate) fn dialog_for_git_error(err: &GitError) -> GitDialogState {
    let code = err.code();
    let (kind, title, message) = error_dialog_copy(code, err);
    GitDialogState {
        kind,
        title: title.to_owned(),
        message,
        command_output: err.format_command_output(),
        show_output: false,
        buttons: error_dialog_buttons(code),
        repo_root: None,
    }
}

fn error_dialog_copy(code: GitErrorCode, err: &GitError) -> (GitDialogKind, &'static str, String) {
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

fn error_dialog_buttons(code: GitErrorCode) -> Vec<GitDialogButton> {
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

/// Builds the VS Code / Cursor Smart Commit prompt when nothing is staged yet.
#[must_use]
pub(crate) fn smart_commit_dialog(message: String, post: PostCommitCommand) -> GitDialogState {
    GitDialogState {
        kind: GitDialogKind::Warning,
        title: String::from("No Staged Changes"),
        message: String::from(
            "There are no staged changes to commit.\n\nWould you like to stage all your changes and commit them directly?",
        ),
        command_output: None,
        show_output: false,
        buttons: vec![
            GitDialogButton::primary(
                "Yes",
                GitDialogAction::RunSmartCommit {
                    message: message.clone(),
                    post,
                    save_always: false,
                },
            ),
            GitDialogButton::secondary(
                "Always",
                GitDialogAction::RunSmartCommit {
                    message,
                    post,
                    save_always: true,
                },
            ),
            GitDialogButton::secondary("Never", GitDialogAction::DeclineSmartCommitNever),
            GitDialogButton::secondary("Cancel", GitDialogAction::Dismiss),
        ],
        repo_root: None,
    }
}

/// Builds the VS Code / Cursor Confirm Sync modal shown before pulling and pushing.
#[must_use]
pub(crate) fn confirm_sync_dialog(upstream: &str, rebase: bool) -> GitDialogState {
    let verb = if rebase {
        "pull (rebase) and push"
    } else {
        "pull and push"
    };
    GitDialogState {
        kind: GitDialogKind::Warning,
        title: String::from("Synchronize Changes"),
        message: format!("This action will {verb} commits from and to \"{upstream}\"."),
        command_output: None,
        show_output: false,
        buttons: vec![
            GitDialogButton::primary(
                "OK",
                GitDialogAction::ConfirmSync {
                    rebase,
                    dont_show_again: false,
                },
            ),
            GitDialogButton::secondary(
                "OK, Don't Show Again",
                GitDialogAction::ConfirmSync {
                    rebase,
                    dont_show_again: true,
                },
            ),
            GitDialogButton::secondary("Cancel", GitDialogAction::Dismiss),
        ],
        repo_root: None,
    }
}

/// Builds the VS Code / Cursor rebased-branch warning before pulling into a rewritten branch.
#[must_use]
pub(crate) fn rebased_branch_dialog(
    branch: &str,
    is_sync: bool,
    rebase: Option<bool>,
) -> GitDialogState {
    GitDialogState {
        kind: GitDialogKind::Warning,
        title: String::from("Branch May Have Been Rebased"),
        message: format!(
            "It looks like the current branch \"{branch}\" might have been rebased. Are you sure you still want to pull into it?"
        ),
        command_output: None,
        show_output: false,
        buttons: vec![
            GitDialogButton::primary(
                "Pull",
                GitDialogAction::ProceedRebasedPull {
                    is_sync,
                    rebase,
                    ignore_always: false,
                },
            ),
            GitDialogButton::secondary(
                "Always Pull",
                GitDialogAction::ProceedRebasedPull {
                    is_sync,
                    rebase,
                    ignore_always: true,
                },
            ),
            GitDialogButton::secondary("Don't Pull", GitDialogAction::Dismiss),
        ],
        repo_root: None,
    }
}

/// Builds the VS Code / Cursor Empty Commit confirmation when there are no changes to commit.
#[must_use]
pub(crate) fn empty_commit_dialog(message: String, post: PostCommitCommand) -> GitDialogState {
    GitDialogState {
        kind: GitDialogKind::Info,
        title: String::from("No Changes to Commit"),
        message: String::from(
            "There are no changes to commit. Would you like to create an empty commit?",
        ),
        command_output: None,
        show_output: false,
        buttons: vec![
            GitDialogButton::primary(
                "Create Empty Commit",
                GitDialogAction::CreateEmptyCommit { message, post },
            ),
            GitDialogButton::secondary("Cancel", GitDialogAction::Dismiss),
        ],
        repo_root: None,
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

impl CresoWorkspace {
    /// Displays a [`GitDialogState`] modal on top of the workspace.
    pub(crate) fn open_git_dialog(&mut self, dialog: GitDialogState, cx: &mut Context<'_, Self>) {
        self.modal.active = Some(ActiveModal::GitDialog(dialog));
        cx.notify();
    }

    /// Displays the VS Code / Cursor-style error modal for a failed Git operation on a specific
    /// repository (primary workspace repo or submodule).
    pub(crate) fn present_git_error_for_repo(
        &mut self,
        err: &GitError,
        repo_root: Option<PathBuf>,
        cx: &mut Context<'_, Self>,
    ) {
        let mut dialog = dialog_for_git_error(err);
        dialog.repo_root = repo_root;
        let status_msg =
            crate::user_error::user_message(crate::user_error::ErrorDomain::Git, &dialog.message);
        self.set_error(status_msg);
        self.open_git_dialog(dialog, cx);
    }

    pub(super) fn render_git_dialog_card(
        dialog: &GitDialogState,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let accent = match dialog.kind {
            GitDialogKind::Error => theme.danger,
            GitDialogKind::Warning => theme.warning,
            GitDialogKind::Info => theme.primary,
        };
        let has_output = dialog.command_output.is_some();
        let show_output = dialog.show_output;

        let mut footer = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2();

        let left_controls = div().flex().items_center().when(has_output, |slot| {
            slot.child(
                Button::new("git-dialog-toggle-output")
                    .small()
                    .ghost()
                    .label(if show_output {
                        "Hide Command Output"
                    } else {
                        "Show Command Output"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(ActiveModal::GitDialog(state)) = &mut this.modal.active {
                            state.show_output = !state.show_output;
                            cx.notify();
                        }
                    })),
            )
        });

        let mut right_buttons = div().flex().flex_row().flex_wrap().items_center().gap_2();
        for (idx, btn) in dialog.buttons.iter().enumerate() {
            let action = btn.action.clone();
            let label = btn.label.clone();
            let button = if btn.primary {
                Button::new(("git-dialog-btn", idx)).small().primary()
            } else {
                Button::new(("git-dialog-btn", idx)).small().secondary()
            };
            right_buttons = right_buttons.child(button.label(label).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.handle_git_dialog_action(action.clone(), window, cx);
                },
            )));
        }

        footer = footer.child(left_controls).child(right_buttons);

        let mut card = div()
            .id("git-dialog-card")
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(540.0))
            .mx_4()
            .gap_3()
            .p_4()
            .rounded_lg()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(accent)
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(accent)
                    .child(dialog.title.clone()),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.foreground)
                    .child(dialog.message.clone()),
            );

        if show_output && let Some(output) = &dialog.command_output {
            card = card.child(
                div()
                    .id("git-dialog-output")
                    .max_h(px(220.0))
                    .overflow_y_scroll()
                    .p_2()
                    .rounded_md()
                    .bg(theme.secondary)
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(output.clone()),
            );
        }

        card.child(footer)
    }

    fn handle_git_dialog_action(
        &mut self,
        action: GitDialogAction,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let repo_root = match &self.modal.active {
            Some(ActiveModal::GitDialog(dialog)) => dialog.repo_root.clone(),
            _ => None,
        }
        .or_else(|| self.root_git_repo_root());
        self.dismiss_modal(window, cx);
        match action {
            GitDialogAction::Dismiss => {}
            GitDialogAction::ShowGitChanges => {
                self.config.sidebar_visible = true;
                self.sidebar_tab = SidebarTab::Git;
                self.refresh_git_async(window, cx);
                cx.notify();
            }
            GitDialogAction::OpenGitProfilePicker => {
                self.open_git_profile_picker(window, cx);
            }
            GitDialogAction::DeclineSmartCommitNever => {
                self.config.git.suggest_smart_commit = false;
                self.persist_config_async(cx);
            }
            other => {
                if let Some(root) = repo_root {
                    self.run_git_dialog_repo_action(root, other, window, cx);
                }
            }
        }
    }

    fn run_git_dialog_repo_action(
        &mut self,
        root: PathBuf,
        action: GitDialogAction,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match action {
            GitDialogAction::RunSyncNow => {
                self.trigger_git_sync(root, None, true, window, cx);
            }
            GitDialogAction::RunSmartCommit {
                message,
                post,
                save_always,
            } => {
                if save_always {
                    self.config.git.enable_smart_commit = true;
                    self.persist_config_async(cx);
                }
                self.execute_git_commit_options(
                    root,
                    CommitOptions {
                        message,
                        all: true,
                        ..Default::default()
                    },
                    post,
                    window,
                    cx,
                );
            }
            GitDialogAction::ConfirmSync {
                rebase,
                dont_show_again,
            } => {
                if dont_show_again {
                    self.config.git.confirm_sync = false;
                    self.persist_config_async(cx);
                }
                self.trigger_git_sync(root, Some(rebase), true, window, cx);
            }
            GitDialogAction::ProceedRebasedPull {
                is_sync,
                rebase,
                ignore_always,
            } => {
                if ignore_always {
                    self.config.git.ignore_rebase_warning = true;
                    self.persist_config_async(cx);
                }
                let op = if is_sync {
                    GitRemoteOperation::Sync {
                        rebase_override: rebase,
                    }
                } else {
                    GitRemoteOperation::Pull { rebase }
                };
                self.run_git_remote_confirmed(root, op, window, cx);
            }
            GitDialogAction::CreateEmptyCommit { message, post } => {
                self.execute_git_commit_options(
                    root,
                    CommitOptions {
                        message,
                        empty: true,
                        ..Default::default()
                    },
                    post,
                    window,
                    cx,
                );
            }
            GitDialogAction::Dismiss
            | GitDialogAction::ShowGitChanges
            | GitDialogAction::OpenGitProfilePicker
            | GitDialogAction::DeclineSmartCommitNever => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use creso_core::PostCommitCommand;
    use creso_git::GitError;

    use super::{
        GitDialogAction, GitDialogKind, confirm_sync_dialog, dialog_for_git_error,
        smart_commit_dialog,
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
}
