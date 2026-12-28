//! Cursor / VS Code-compatible remote & commit flows: Sync, Pull, Push, Smart Commit,
//! Confirm Sync, Rebase Warning, Post-Commit commands, Amend, and Undo Commit.

use std::path::{Path, PathBuf};

use creso_core::PostCommitCommand;
use creso_git::{CommitOptions, ForcePushMode, GitCancelToken, GitRepo};
use creso_kit::{Context, Window};
use creso_ui_git::git_panel::force_push::force_push_needs_confirmation;

use super::CresoWorkspace;
use super::git_worktree::{DirtyBufferPolicy, WorktreeReport};
use crate::app_state;
use crate::git_panel::{GitOperationStatus, GitRemoteOperation};
use crate::modals::git_dialog::{
    confirm_sync_dialog, empty_commit_dialog, rebased_branch_dialog, smart_commit_dialog,
};

impl CresoWorkspace {
    /// Entry point for Cursor / VS Code-compatible Sync (from Git panel or bottom status bar).
    ///
    /// - Without upstream: publishes the branch immediately (`git push -u`).
    /// - With `confirm_sync` enabled (and `!skip_confirm`): opens the Confirm Sync modal.
    /// - Otherwise runs the rebased-branch check and executes Sync via the serialized queue.
    pub(crate) fn trigger_git_sync(
        &mut self,
        repo_root: PathBuf,
        rebase_override: Option<bool>,
        skip_confirm: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(summary) = self.git_summary_for_root(&repo_root).cloned() else {
            return;
        };
        if summary.detached {
            self.set_error(tr!("git.git_remote.cannot_sync_a_detached_head_switch"));
            cx.notify();
            return;
        }
        let Some(upstream) = summary.upstream.clone() else {
            // VS Code / Cursor parity: Sync on an unpublished branch publishes it directly.
            self.run_git_remote_confirmed(repo_root, GitRemoteOperation::Publish, window, cx);
            return;
        };

        let effective_rebase = rebase_override.unwrap_or(self.config.git.rebase_when_sync);
        if self.config.git.confirm_sync && !skip_confirm {
            self.open_git_dialog(
                confirm_sync_dialog(&upstream, effective_rebase).with_repo_root(repo_root),
                cx,
            );
            return;
        }

        self.check_rebased_and_run_remote(
            repo_root,
            GitRemoteOperation::Sync { rebase_override },
            summary.branch,
            window,
            cx,
        );
    }

    /// Entry point for Cursor / VS Code-compatible Pull (`rebase: None` respects Git config).
    pub(crate) fn trigger_git_pull(
        &mut self,
        repo_root: PathBuf,
        rebase: Option<bool>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(summary) = self.git_summary_for_root(&repo_root).cloned() else {
            return;
        };
        if summary.detached || summary.upstream.is_none() {
            self.run_git_remote_confirmed(
                repo_root,
                GitRemoteOperation::Pull { rebase },
                window,
                cx,
            );
            return;
        }
        self.check_rebased_and_run_remote(
            repo_root,
            GitRemoteOperation::Pull { rebase },
            summary.branch,
            window,
            cx,
        );
    }

    /// Checks `check_if_maybe_rebased` before running Pull or Sync (when warning is enabled).
    fn check_rebased_and_run_remote(
        &mut self,
        repo_root: PathBuf,
        operation: GitRemoteOperation,
        branch: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.config.git.ignore_rebase_warning {
            self.run_git_remote_confirmed(repo_root, operation, window, cx);
            return;
        }
        let Some(repo) = self.git_repo_for_root(&repo_root) else {
            return;
        };
        let root = repo.root().to_path_buf();
        let branch_check = branch.clone();
        cx.spawn_in(window, async move |this, cx| {
            let maybe_rebased = cx
                .background_executor()
                .spawn(async move {
                    repo.check_if_maybe_rebased(&branch_check)
                        .inspect_err(|err| {
                            tracing::warn!(%err, "Could not check whether the branch was rebased");
                        })
                        .unwrap_or(false)
                })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                if !ws.has_git_repo(&root) {
                    return;
                }
                if maybe_rebased {
                    let (is_sync, rebase) = match operation {
                        GitRemoteOperation::Sync { rebase_override } => (true, rebase_override),
                        GitRemoteOperation::Pull { rebase } => (false, rebase),
                        _ => (false, None),
                    };
                    ws.open_git_dialog(
                        rebased_branch_dialog(&branch, is_sync, rebase).with_repo_root(root),
                        cx,
                    );
                } else {
                    ws.run_git_remote_confirmed(root, operation, window, cx);
                }
            });
        })
        .detach();
    }

    /// Executes a remote operation through the serialized queue (after any confirmation dialogs).
    pub(crate) fn run_git_remote_confirmed(
        &mut self,
        repo_root: PathBuf,
        operation: GitRemoteOperation,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if matches!(
            operation,
            GitRemoteOperation::Pull { .. } | GitRemoteOperation::Sync { .. }
        ) {
            self.enqueue_git_user_job(window, cx, move |ws, window, cx| {
                let settings = ws.config.git.clone();
                let cancel = GitCancelToken::new();
                ws.git.remote_cancel = Some(cancel.clone());
                let branch = match operation {
                    GitRemoteOperation::Sync { .. } => ws
                        .git_summary_for_root(&repo_root)
                        .map(|summary| summary.branch.clone()),
                    _ => None,
                };
                ws.run_worktree_action_queued(
                    &repo_root,
                    operation.progress(),
                    true,
                    WorktreeReport::Panel(operation.success().to_owned()),
                    None,
                    DirtyBufferPolicy::SkipDirtyReload,
                    move |repo| {
                        let repo = repo.with_cancel_token(cancel);
                        operation.run(&repo, &settings, branch.as_deref())
                    },
                    window,
                    cx,
                );
            });
            return;
        }

        let settings = self.config.git.clone();
        self.run_git_panel_operation(
            repo_root,
            operation.progress(),
            operation.success().to_owned(),
            Some(GitCancelToken::new()),
            move |repo| operation.run(&repo, &settings, None),
            window,
            cx,
        );
    }

    /// Dispatches any [`GitRemoteOperation`] with appropriate confirmation dialogs.
    pub(crate) fn run_git_remote_async(
        &mut self,
        repo_root: PathBuf,
        operation: GitRemoteOperation,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match operation {
            GitRemoteOperation::Sync { rebase_override } => {
                self.trigger_git_sync(repo_root, rebase_override, false, window, cx);
            }
            GitRemoteOperation::Pull { rebase } => {
                self.trigger_git_pull(repo_root, rebase, window, cx);
            }
            GitRemoteOperation::Push { force }
                if force != ForcePushMode::None && !self.config.git.allow_force_push =>
            {
                self.set_error(tr!("git.git_remote.force_push_is_turned_off_allow"));
                cx.notify();
            }
            GitRemoteOperation::Push { force } if force_push_needs_confirmation(force) => {
                self.confirm_plain_force_push(repo_root, operation, window, cx);
            }
            GitRemoteOperation::Fetch { .. }
            | GitRemoteOperation::Push { .. }
            | GitRemoteOperation::Publish => {
                self.run_git_remote_confirmed(repo_root, operation, window, cx);
            }
        }
    }

    /// Asks before a plain `git push --force`, which can overwrite commits on the remote that
    /// were never fetched. Force-with-lease runs without asking.
    fn confirm_plain_force_push(
        &self,
        repo_root: PathBuf,
        operation: GitRemoteOperation,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let upstream = self
            .git_summary_for_root(&repo_root)
            .and_then(|summary| summary.upstream.as_ref())
            .map_or_else(
                || String::from(tr!("git.git_remote.the_upstream_branch")),
                |name| format!("\"{name}\""),
            );
        let answer =
            crate::modals::ConfirmDialog::new("git-force-push", tr!("git.git_remote.force_push_2"))
                .detail(tr!("git.git_remote.this_runs_git_push_force_to", upstream))
                .secondary(tr!("common.cancel"))
                .danger(tr!("git.git_remote.force_push"))
                .open(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Some(1) {
                return;
            }
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.has_git_repo(&repo_root) {
                    ws.run_git_remote_confirmed(repo_root, operation, window, cx);
                }
            });
        })
        .detach();
    }

    /// Cancels the network operation running for `repo_root` (Cancel in the Git panel or on the
    /// status bar Sync button). The result arrives as a cancelled error and the queue moves on.
    pub(crate) fn cancel_git_remote_operation(
        &mut self,
        repo_root: &Path,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(token) = self.git.remote_cancel.as_ref() else {
            return;
        };
        if !self
            .git_operation_status_for_root(repo_root)
            .is_some_and(GitOperationStatus::is_remote_running)
        {
            return;
        }
        token.cancel();
        self.set_git_operation_status_for_root(
            repo_root,
            Some(GitOperationStatus::running_remote(tr!(
                "git.git_remote.cancelling"
            ))),
        );
        self.set_info(tr!("git.git_remote.cancelling"));
        cx.notify();
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Internal panel runner forwarding target repo, progress copy, cancel token, and closure"
    )]
    /// Runs `operation` through the serialized queue. A `cancel` token marks it as a network
    /// operation the user can cancel from the Git panel and the status bar.
    pub(super) fn run_git_panel_operation(
        &mut self,
        repo_root: PathBuf,
        progress: &'static str,
        success: String,
        cancel: Option<GitCancelToken>,
        operation: impl FnOnce(GitRepo) -> Result<(), creso_git::GitError> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.enqueue_git_user_job(window, cx, move |ws, window, cx| {
            let queue_gen = ws.git.queue.generation();
            let Some(repo) = ws.git_repo_for_root(&repo_root) else {
                ws.finish_git_queue_step(queue_gen, window, cx);
                return;
            };
            if ws.git_repo_is_busy(cx) {
                ws.finish_git_queue_step(queue_gen, window, cx);
                return;
            }
            let status = if cancel.is_some() {
                GitOperationStatus::running_remote(progress)
            } else {
                GitOperationStatus::running_local(progress)
            };
            ws.set_git_operation_status_for_root(&repo_root, Some(status));
            ws.git.remote_cancel.clone_from(&cancel);
            let repo = match cancel {
                Some(token) => repo.with_cancel_token(token),
                None => repo,
            };
            ws.set_info(progress);
            cx.notify();

            let root = repo.root().to_path_buf();
            cx.spawn_in(window, async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { operation(repo) })
                    .await;
                let _ = this.update_in(cx, |ws, window, cx| {
                    if ws.has_git_repo(&root) {
                        let status = match result {
                            Ok(()) => {
                                ws.set_info(success.clone());
                                Some(GitOperationStatus::Finished(success))
                            }
                            Err(error) if error.is_cancelled() => {
                                ws.set_info(tr!("git.shared.cancelled"));
                                Some(GitOperationStatus::Cancelled)
                            }
                            Err(error) => {
                                ws.present_git_error_for_repo(&error, Some(root.clone()), cx);
                                None
                            }
                        };
                        ws.set_git_operation_status_for_root(&root, status);
                        ws.refresh_git_async(window, cx);
                        cx.notify();
                    }
                    ws.finish_git_queue_step(queue_gen, window, cx);
                });
            })
            .detach();
        });
    }

    /// Returns whether a commit for the repository at `root` is queued or running.
    pub(crate) fn git_commit_pending(&self, root: &Path) -> bool {
        self.git
            .pending_commits
            .is_pending(root, self.git.queue.generation())
    }

    /// Cursor / VS Code-compatible Commit flow:
    ///
    /// - During rebase/merge (with no conflicts): continues the rebase or merge.
    /// - When nothing is staged but working-tree changes exist: applies Smart Commit or opens
    ///   the Smart Commit confirmation modal (`Yes` / `Always` / `Never` / `Cancel`).
    /// - When there are zero changes: offers to create an empty commit.
    /// - Optionally runs `Push` or `Sync` immediately after a successful commit.
    pub(crate) fn git_commit_with_post_async(
        &mut self,
        repo_root: PathBuf,
        post: PostCommitCommand,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.git_commit_pending(&repo_root) {
            return;
        }
        let Some(summary) = self.git_summary_for_root(&repo_root).cloned() else {
            return;
        };
        if summary.in_rebase && summary.conflicted.is_empty() {
            self.git_continue_rebase_async(repo_root, window, cx);
            return;
        }
        if summary.in_merge && summary.conflicted.is_empty() {
            self.git_continue_merge_async(repo_root, window, cx);
            return;
        }

        let Some(input) = self.git_commit_input_for_root(&repo_root).cloned() else {
            return;
        };
        let message = input.read(cx).value().to_string();
        if message.trim().is_empty() {
            self.set_error(tr!("git.git_remote.enter_a_commit_message_first"));
            cx.notify();
            return;
        }

        let no_staged = summary.staged.is_empty();
        let has_unstaged = !summary.unstaged.is_empty() || !summary.untracked.is_empty();

        if no_staged && !has_unstaged {
            self.open_git_dialog(
                empty_commit_dialog(message, post).with_repo_root(repo_root),
                cx,
            );
            return;
        }

        if no_staged && has_unstaged {
            if self.config.git.enable_smart_commit {
                self.execute_git_commit_options(
                    repo_root,
                    CommitOptions {
                        message,
                        all: true,
                        ..Default::default()
                    },
                    post,
                    window,
                    cx,
                );
            } else if self.config.git.suggest_smart_commit {
                self.open_git_dialog(
                    smart_commit_dialog(message, post).with_repo_root(repo_root),
                    cx,
                );
            } else {
                self.set_error(tr!("git.git_remote.there_are_no_staged_changes_to"));
                cx.notify();
            }
            return;
        }

        self.execute_git_commit_options(
            repo_root,
            CommitOptions {
                message,
                ..Default::default()
            },
            post,
            window,
            cx,
        );
    }

    pub(crate) fn execute_git_commit_options(
        &mut self,
        repo_root: PathBuf,
        options: CommitOptions,
        post: PostCommitCommand,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        // Marked before queueing so the button spins on the next frame and no second commit for
        // this repository can be queued while this one waits or runs.
        let pending_gen = self.git.queue.generation();
        if !self.git.pending_commits.try_begin(&repo_root, pending_gen) {
            return;
        }
        cx.notify();
        self.enqueue_git_user_job(window, cx, move |ws, window, cx| {
            let queue_gen = ws.git.queue.generation();
            let Some(repo) = ws.git_repo_for_root(&repo_root) else {
                ws.git.pending_commits.finish(&repo_root, pending_gen);
                cx.notify();
                ws.finish_git_queue_step(queue_gen, window, cx);
                return;
            };
            ws.set_git_operation_status_for_root(
                &repo_root,
                Some(GitOperationStatus::running_local(tr!(
                    "git.git_remote.creating_commit"
                ))),
            );
            let root = repo_root;
            let sent = options.message.clone();
            cx.notify();

            cx.spawn_in(window, async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        repo.commit_with_options(&options)?;
                        Ok::<_, creso_git::GitError>(
                            repo.head_commit_message().unwrap_or(options.message),
                        )
                    })
                    .await;

                let _ = this.update_in(cx, |ws, window, cx| {
                    ws.git.pending_commits.finish(&root, pending_gen);
                    if let Ok(message) = &result {
                        app_state::remember_git_commit_message(&root, message, cx);
                    }
                    let mut run_post = None;
                    if ws.has_git_repo(&root) {
                        let notice = match result {
                            Ok(_) => {
                                ws.clear_sent_commit_message(&root, &sent, window, cx);
                                ws.git.clear_active_diff();
                                ws.set_info(tr!("git.git_remote.commit_created_locally"));
                                ws.refresh_git_async(window, cx);
                                run_post = Some(post);
                                Some(GitOperationStatus::Finished(
                                    tr!("git.git_remote.commit_created_locally").to_owned(),
                                ))
                            }
                            Err(err) => {
                                ws.present_git_error_for_repo(&err, Some(root.clone()), cx);
                                None
                            }
                        };
                        ws.set_git_operation_status_for_root(&root, notice);
                        cx.notify();
                    }
                    ws.finish_git_queue_step(queue_gen, window, cx);
                    match run_post {
                        Some(PostCommitCommand::Push) => {
                            ws.run_git_remote_confirmed(
                                root,
                                GitRemoteOperation::Push {
                                    force: ForcePushMode::None,
                                },
                                window,
                                cx,
                            );
                        }
                        Some(PostCommitCommand::Sync) => {
                            ws.trigger_git_sync(root, None, true, window, cx);
                        }
                        Some(PostCommitCommand::None) | None => {}
                    }
                });
            })
            .detach();
        });
    }

    /// Undoes the last commit with a soft reset, keeping its changes staged and putting its
    /// message back into the commit input. A commit that is already on the upstream asks first,
    /// unless `allow_if_pushed` says the user already confirmed.
    pub(crate) fn git_undo_last_commit_async(
        &mut self,
        repo_root: PathBuf,
        allow_if_pushed: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !allow_if_pushed
            && self
                .git_summary_for_root(&repo_root)
                .is_some_and(creso_git::RepoSummary::head_is_pushed)
        {
            self.confirm_undo_pushed_commit(repo_root, window, cx);
            return;
        }

        self.enqueue_git_user_job(window, cx, move |ws, window, cx| {
            let queue_gen = ws.git.queue.generation();
            let Some(repo) = ws.git_repo_for_root(&repo_root) else {
                ws.finish_git_queue_step(queue_gen, window, cx);
                return;
            };
            ws.set_git_operation_status_for_root(
                &repo_root,
                Some(GitOperationStatus::running_local(tr!(
                    "git.git_remote.undoing_local_commit"
                ))),
            );
            let root = repo.root().to_path_buf();
            cx.notify();

            cx.spawn_in(window, async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { repo.undo_last_commit(allow_if_pushed) })
                    .await;

                let _ = this.update_in(cx, |ws, window, cx| {
                    if ws.has_git_repo(&root) {
                        let notice = match result {
                            Ok(message) => {
                                if let Some(input) = ws.git_commit_input_for_root(&root).cloned() {
                                    input.update(cx, |input, cx| {
                                        input.set_value(&message, window, cx);
                                    });
                                }
                                ws.git.clear_active_diff();
                                ws.set_info(tr!(
                                    "git.git_remote.undid_last_commit_changes_kept_staged"
                                ));
                                ws.refresh_git_async(window, cx);
                                Some(GitOperationStatus::Finished(
                                    tr!("git.git_remote.undid_last_commit_changes_kept_staged")
                                        .to_owned(),
                                ))
                            }
                            // The cached summary was stale: the commit is pushed after all.
                            Err(creso_git::GitError::CommitAlreadyPushed) => {
                                ws.confirm_undo_pushed_commit(root.clone(), window, cx);
                                None
                            }
                            Err(err) => {
                                ws.present_git_error_for_repo(&err, Some(root.clone()), cx);
                                None
                            }
                        };
                        ws.set_git_operation_status_for_root(&root, notice);
                        cx.notify();
                    }
                    ws.finish_git_queue_step(queue_gen, window, cx);
                });
            })
            .detach();
        });
    }

    pub(crate) fn git_amend_async(
        &mut self,
        repo_root: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self
            .git_summary_for_root(&repo_root)
            .is_some_and(|s| s.upstream.is_some() && s.ahead == 0)
        {
            self.set_error(tr!("git.git_remote.cannot_amend_last_commit_is_already"));
            cx.notify();
            return;
        }

        let Some(input) = self.git_commit_input_for_root(&repo_root).cloned() else {
            return;
        };
        let sent = input.read(cx).value().to_string();
        let message_opt = (!sent.trim().is_empty()).then(|| sent.clone());

        self.enqueue_git_user_job(window, cx, move |ws, window, cx| {
            let queue_gen = ws.git.queue.generation();
            let Some(repo) = ws.git_repo_for_root(&repo_root) else {
                ws.finish_git_queue_step(queue_gen, window, cx);
                return;
            };
            let root = repo.root().to_path_buf();
            ws.set_git_operation_status_for_root(
                &root,
                Some(GitOperationStatus::running_local(tr!(
                    "git.git_remote.amending_commit"
                ))),
            );
            cx.notify();

            cx.spawn_in(window, async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        repo.amend(message_opt.as_deref(), false)?;
                        Ok::<_, creso_git::GitError>(
                            repo.head_commit_message()
                                .unwrap_or_else(|_| message_opt.unwrap_or_default()),
                        )
                    })
                    .await;
                let _ = this.update_in(cx, |ws, window, cx| {
                    if let Ok(message) = &result {
                        app_state::remember_git_commit_message(&root, message, cx);
                    }
                    if ws.has_git_repo(&root) {
                        let notice = match result {
                            Ok(_) => {
                                ws.clear_sent_commit_message(&root, &sent, window, cx);
                                ws.git.clear_active_diff();
                                ws.set_info(tr!("git.git_remote.amended_last_commit"));
                                ws.refresh_git_async(window, cx);
                                Some(GitOperationStatus::Finished(
                                    tr!("git.git_remote.amended_last_commit").to_owned(),
                                ))
                            }
                            Err(err) => {
                                ws.present_git_error_for_repo(&err, Some(root.clone()), cx);
                                None
                            }
                        };
                        ws.set_git_operation_status_for_root(&root, notice);
                        cx.notify();
                    }
                    ws.finish_git_queue_step(queue_gen, window, cx);
                });
            })
            .detach();
        });
    }
}
