//! Cursor / VS Code-style Git error and confirmation modals.
//!
//! Translates typed [`GitError`] failures into clear, actionable dialogs with an
//! expandable full command output pane, and provides interactive prompts for
//! Smart Commit, Confirm Sync, Rebased Branch Warning, and Empty Commit.

use std::path::PathBuf;

use creso_core::PostCommitCommand;
use creso_git::{CommitOptions, GitError};
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::{ActiveTheme, Sizable as _};
use creso_kit::{
    ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use super::{ActiveModal, CresoWorkspace};
use crate::git_panel::{GitRemoteOperation, SidebarTab};

mod error_copy;

use error_copy::{error_dialog_buttons, error_dialog_copy};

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

    /// Whether the dialog reports a failure, so it offers **Copy** and **Ask Agent**: every
    /// error, and warnings that carry command output (merge, stash, or cherry-pick conflicts).
    /// Confirmations and informational prompts do not.
    #[must_use]
    pub(crate) const fn offers_error_actions(&self) -> bool {
        match self.kind {
            GitDialogKind::Error => true,
            GitDialogKind::Warning => self.command_output.is_some(),
            GitDialogKind::Info => false,
        }
    }

    /// The full failure as plain text: title, message, and the command output when present.
    #[must_use]
    pub(crate) fn error_details_text(&self) -> String {
        let mut text = format!("{}\n\n{}", self.title.trim(), self.message.trim());
        if let Some(output) = self
            .command_output
            .as_deref()
            .map(str::trim_end)
            .filter(|output| !output.trim().is_empty())
        {
            text.push_str(tr!("dialogs.git_dialog.command_output"));
            text.push_str(output);
        }
        text
    }
}

/// Builds an error modal for a Git failure that only has a message (for example an operation
/// that could not start because open files have unsaved edits).
#[must_use]
pub(crate) fn dialog_for_git_message(message: String) -> GitDialogState {
    GitDialogState {
        kind: GitDialogKind::Error,
        title: tr!("dialogs.shared.git_error").to_owned(),
        message,
        command_output: None,
        show_output: false,
        buttons: vec![GitDialogButton::primary(
            tr!("common.close"),
            GitDialogAction::Dismiss,
        )],
        repo_root: None,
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

/// Builds the VS Code / Cursor Smart Commit prompt when nothing is staged yet.
#[must_use]
pub(crate) fn smart_commit_dialog(message: String, post: PostCommitCommand) -> GitDialogState {
    GitDialogState {
        kind: GitDialogKind::Warning,
        title: String::from(tr!("dialogs.git_dialog.no_staged_changes")),
        message: String::from(tr!("dialogs.git_dialog.there_are_no_staged_changes_to")),
        command_output: None,
        show_output: false,
        buttons: vec![
            GitDialogButton::primary(
                tr!("dialogs.git_dialog.yes"),
                GitDialogAction::RunSmartCommit {
                    message: message.clone(),
                    post,
                    save_always: false,
                },
            ),
            GitDialogButton::secondary(
                tr!("dialogs.git_dialog.always"),
                GitDialogAction::RunSmartCommit {
                    message,
                    post,
                    save_always: true,
                },
            ),
            GitDialogButton::secondary(
                tr!("dialogs.git_dialog.never"),
                GitDialogAction::DeclineSmartCommitNever,
            ),
            GitDialogButton::secondary(tr!("common.cancel"), GitDialogAction::Dismiss),
        ],
        repo_root: None,
    }
}

/// Builds the VS Code / Cursor Confirm Sync modal shown before pulling and pushing.
#[must_use]
pub(crate) fn confirm_sync_dialog(upstream: &str, rebase: bool) -> GitDialogState {
    let verb = if rebase {
        tr!("dialogs.git_dialog.pull_rebase_and_push")
    } else {
        tr!("dialogs.git_dialog.pull_and_push")
    };
    GitDialogState {
        kind: GitDialogKind::Warning,
        title: String::from(tr!("dialogs.git_dialog.synchronize_changes")),
        message: tr!(
            "dialogs.git_dialog.this_action_will_commits_from_and",
            verb,
            upstream
        ),
        command_output: None,
        show_output: false,
        buttons: vec![
            GitDialogButton::primary(
                tr!("common.ok"),
                GitDialogAction::ConfirmSync {
                    rebase,
                    dont_show_again: false,
                },
            ),
            GitDialogButton::secondary(
                tr!("dialogs.git_dialog.ok_dont_show_again"),
                GitDialogAction::ConfirmSync {
                    rebase,
                    dont_show_again: true,
                },
            ),
            GitDialogButton::secondary(tr!("common.cancel"), GitDialogAction::Dismiss),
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
        title: String::from(tr!("dialogs.git_dialog.branch_may_have_been_rebased")),
        message: tr!(
            "dialogs.git_dialog.it_looks_like_the_current_branch",
            branch
        ),
        command_output: None,
        show_output: false,
        buttons: vec![
            GitDialogButton::primary(
                tr!("dialogs.git_dialog.pull"),
                GitDialogAction::ProceedRebasedPull {
                    is_sync,
                    rebase,
                    ignore_always: false,
                },
            ),
            GitDialogButton::secondary(
                tr!("dialogs.git_dialog.always_pull"),
                GitDialogAction::ProceedRebasedPull {
                    is_sync,
                    rebase,
                    ignore_always: true,
                },
            ),
            GitDialogButton::secondary(
                tr!("dialogs.git_dialog.dont_pull"),
                GitDialogAction::Dismiss,
            ),
        ],
        repo_root: None,
    }
}

/// Builds the VS Code / Cursor Empty Commit confirmation when there are no changes to commit.
#[must_use]
pub(crate) fn empty_commit_dialog(message: String, post: PostCommitCommand) -> GitDialogState {
    GitDialogState {
        kind: GitDialogKind::Info,
        title: String::from(tr!("dialogs.git_dialog.no_changes_to_commit")),
        message: String::from(tr!("dialogs.git_dialog.there_are_no_changes_to_commit")),
        command_output: None,
        show_output: false,
        buttons: vec![
            GitDialogButton::primary(
                tr!("dialogs.git_dialog.create_empty_commit"),
                GitDialogAction::CreateEmptyCommit { message, post },
            ),
            GitDialogButton::secondary(tr!("common.cancel"), GitDialogAction::Dismiss),
        ],
        repo_root: None,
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
        self.show_git_error_dialog(dialog, cx);
    }

    /// Like [`Self::present_git_error_for_repo`] for a failure that only has a message.
    pub(crate) fn present_git_message_error(
        &mut self,
        message: String,
        repo_root: Option<PathBuf>,
        cx: &mut Context<'_, Self>,
    ) {
        let mut dialog = dialog_for_git_message(message);
        dialog.repo_root = repo_root;
        self.show_git_error_dialog(dialog, cx);
    }

    /// The modal is the only report of the failure: the status bar keeps no truncated copy,
    /// and a progress notice such as `Pushing…` from the failed operation is cleared.
    fn show_git_error_dialog(&mut self, dialog: GitDialogState, cx: &mut Context<'_, Self>) {
        tracing::warn!(title = %dialog.title, message = %dialog.message, "Git operation failed");
        self.clear_info_notice();
        self.open_git_dialog(dialog, cx);
    }

    /// Footer: Copy / command output toggles on the left, Ask Agent and the dialog buttons on the
    /// right.
    fn render_git_dialog_footer(dialog: &GitDialogState, cx: &Context<'_, Self>) -> creso_kit::Div {
        let has_output = dialog.command_output.is_some();
        let show_output = dialog.show_output;
        let error_actions = dialog.offers_error_actions();

        let footer = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2();

        let left_controls = div()
            .flex()
            .items_center()
            .gap_1()
            .when(error_actions, |slot| {
                slot.child(
                    Button::new("git-dialog-copy")
                        .small()
                        .ghost()
                        .label(tr!("common.copy"))
                        .tooltip(tr!(
                            "dialogs.git_dialog.copy_the_full_error_including_command"
                        ))
                        .on_click(cx.listener(|this, _, _, cx| this.copy_git_dialog_error(cx))),
                )
            })
            .when(has_output, |slot| {
                slot.child(
                    Button::new("git-dialog-toggle-output")
                        .small()
                        .ghost()
                        .label(if show_output {
                            tr!("dialogs.git_dialog.hide_command_output")
                        } else {
                            tr!("dialogs.git_dialog.show_command_output")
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
        if error_actions {
            right_buttons = right_buttons.child(
                Button::new("git-dialog-ask-agent")
                    .small()
                    .secondary()
                    .label(tr!("dialogs.git_dialog.ask_agent"))
                    .tooltip(tr!("dialogs.git_dialog.start_a_new_agent_chat_with"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.ask_agent_about_git_dialog(window, cx);
                    })),
            );
        }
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

        footer.child(left_controls).child(right_buttons)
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
        let show_output = dialog.show_output;
        let footer = Self::render_git_dialog_footer(dialog, cx);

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

    /// Copies the open error dialog's full details to the system clipboard.
    fn copy_git_dialog_error(&mut self, cx: &mut Context<'_, Self>) {
        let Some(ActiveModal::GitDialog(dialog)) = &self.modal.active else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(dialog.error_details_text()));
        self.set_info(tr!("dialogs.git_dialog.copied_git_error_to_clipboard"));
        cx.notify();
    }

    /// Closes the error dialog and attaches its full details to a new agent chat.
    fn ask_agent_about_git_dialog(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(ActiveModal::GitDialog(dialog)) = &self.modal.active else {
            return;
        };
        let details = dialog.error_details_text();
        self.dismiss_modal(window, cx);
        self.with_chat(cx, |chat, cx| {
            chat.attach_text_to_new_agent_chat("git-error", &details, window, cx);
        });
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
mod tests;
