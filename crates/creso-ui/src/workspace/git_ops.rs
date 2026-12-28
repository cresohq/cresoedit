//! Git mutations, serialized operation queue dispatch, and background status/fetch refresh.

mod file_changes;
mod policy;
mod reading;
mod refresh;
mod remote_fetch;
mod untrusted;

use std::path::{Path, PathBuf};
use std::time::Instant;

use creso_git::{GitRepo, RepoSummary, StashEntry, StashOptions};
use creso_kit::{Context, Window};

pub(crate) use self::file_changes::{FileChangeRefresh, refresh_after_file_change};
use self::policy::{
    GIT_AUTO_REFRESH_TICK, GIT_FULL_FETCH_REFRESH, GIT_HIDDEN_REFRESH, GIT_STATUS_REFRESH_VISIBLE,
    git_auto_refresh_policy,
};
pub(super) use self::reading::apply_bound_profile;
use self::reading::{GitReading, report_problem};
use super::CresoWorkspace;
use super::git_queue::{GitRefreshScope, GitUserJobKind};
use super::git_selection::optimistic::{optimistically_stage_all, optimistically_unstage_all};
use crate::git_panel::SidebarTab;

/// Queued user-initiated Git action awaiting execution in [`super::git_queue::GitOpQueue`].
pub(crate) type GitQueuedJob =
    Box<dyn FnOnce(&mut CresoWorkspace, &mut Window, &mut Context<'_, CresoWorkspace>)>;

/// What a [`CresoWorkspace::run_git_mutation`] changes, which decides when it runs and what it
/// refreshes afterwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GitMutationKind {
    /// Index only (stage, unstage, hunks): runs during a background fetch and refreshes status.
    Index,
    /// Branches: waits for a background fetch and reloads the project afterwards.
    Branch,
}

/// How much of the remotes a background refresh should pull.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GitRemoteFetchScope {
    /// Current branch upstream only (cheap, frequent).
    Upstream,
    /// All remotes with prune (branch-list freshness).
    All,
}

impl CresoWorkspace {
    pub(super) fn schedule_git_auto_refresh(window: &Window, cx: &Context<'_, Self>) {
        cx.spawn_in(window, async move |this, cx| {
            // The clock of the timer below, which does not follow real time in tests.
            let now = cx.background_executor().now();
            let mut last_status_refresh =
                now.checked_sub(GIT_STATUS_REFRESH_VISIBLE).unwrap_or(now);
            // Eligible right away so the Sync button shows incoming commits soon after open.
            let mut last_fetch_refresh = now.checked_sub(GIT_HIDDEN_REFRESH).unwrap_or(now);
            // Start eligible for a full fetch shortly after open so the branch list is not stuck
            // on a cold cache until the first 5-minute tick.
            let mut last_full_fetch_refresh =
                now.checked_sub(GIT_FULL_FETCH_REFRESH).unwrap_or(now);
            let mut was_focused = false;

            loop {
                cx.background_executor().timer(GIT_AUTO_REFRESH_TICK).await;
                let now = cx.background_executor().now();
                let since = |last: Instant| now.saturating_duration_since(last);
                let state = this.update_in(cx, |ws, window, cx| {
                    let git_visible =
                        ws.config.sidebar_visible && ws.sidebar_tab == SidebarTab::Git;
                    let git_focused = git_visible && ws.explorer.focus_handle.is_focused(window);
                    let has_upstream = ws.any_git_repo_has_upstream();
                    let policy = git_auto_refresh_policy(git_visible, git_focused, has_upstream);
                    let busy = ws.git_repo_is_busy(cx)
                        || ws.git.queue.is_busy()
                        || ws.any_git_operation_running();

                    if busy {
                        return (git_focused, false, false, false);
                    }

                    let Some(policy) = policy else {
                        return (git_focused, false, false, false);
                    };

                    let focus_refresh = git_focused && !was_focused;
                    // Focus gain triggers a fast local status refresh only; periodic network fetch
                    // runs strictly on `fetch_interval` when an upstream exists so clicking in the
                    // Git sidebar never stalls interactive actions on a network fetch.
                    let should_full_fetch = policy.full_fetch
                        && since(last_full_fetch_refresh) >= GIT_FULL_FETCH_REFRESH;
                    let should_upstream_fetch = !should_full_fetch
                        && policy
                            .fetch_interval
                            .is_some_and(|interval| since(last_fetch_refresh) >= interval);
                    let should_fetch = should_full_fetch || should_upstream_fetch;
                    let should_refresh = should_fetch
                        || focus_refresh
                        || since(last_status_refresh) >= policy.status_interval;

                    if should_full_fetch {
                        ws.refresh_git_with_remote_async(GitRemoteFetchScope::All, window, cx);
                    } else if should_upstream_fetch {
                        ws.refresh_git_with_remote_async(GitRemoteFetchScope::Upstream, window, cx);
                    } else if focus_refresh {
                        ws.refresh_git_async(window, cx);
                    } else if should_refresh {
                        file_changes::refresh_regularly(ws, window, cx);
                    }

                    (
                        git_focused,
                        should_refresh,
                        should_upstream_fetch || should_full_fetch,
                        should_full_fetch,
                    )
                });

                let Ok((is_focused, refreshed, fetched, full_fetched)) = state else {
                    break;
                };
                was_focused = is_focused;
                if refreshed {
                    last_status_refresh = now;
                }
                if fetched {
                    last_fetch_refresh = now;
                }
                if full_fetched {
                    last_full_fetch_refresh = now;
                }
            }
        })
        .detach();
    }

    pub(super) fn discover_and_refresh_git(
        &mut self,
        root_path: &Path,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let previous_repo = self.git.repo.take();
        self.git.discover_epoch = self.git.discover_epoch.wrapping_add(1).max(1);
        let discover_epoch = self.git.discover_epoch;
        self.git.clear_repository();
        // Looking again at the same folder keeps the notice until the result is known.
        self.git
            .untrusted
            .take_if(|untrusted| untrusted.path != root_path);

        let project_root = root_path.to_path_buf();
        let probe_path = project_root.clone();
        let profiles = self.config.git_profiles.clone();
        let bindings = self.config.git_profile_bindings.clone();

        cx.spawn_in(window, async move |this, cx| {
            let discovered = cx
                .background_executor()
                .spawn(async move {
                    let repo = GitRepo::discover(&probe_path)?;
                    let profile_set = apply_bound_profile(&repo, &profiles, &bindings);
                    let reading =
                        GitReading::complete(&repo, repo.status(), &profiles, &bindings, &[]);
                    Ok((repo, reading, profile_set))
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.git.discover_epoch != discover_epoch {
                    // A newer discovery replaced this one.
                    return;
                }
                ws.git.discover_epoch = 0;
                if ws.explorer.tree.as_ref().map(|tree| &tree.root_path) != Some(&project_root) {
                    return;
                }
                untrusted::update_notice(&mut ws.git.untrusted, &discovered);
                if let Ok((repo, reading, profile_set)) = discovered {
                    if previous_repo
                        .as_ref()
                        .is_none_or(|old| old.root() != repo.root())
                    {
                        ws.git.commit_input = Self::create_git_commit_input(window, cx);
                    }
                    ws.git.repo = Some(repo);
                    report_problem(ws, reading.problem.as_deref());
                    if let Err(err) = profile_set {
                        tracing::warn!(%err, "Could not set the identity of the Git profile");
                        ws.set_error(tr!("git.git_ops.could_not_set_the_profile", err));
                    }
                    ws.git.summary = reading.summary.map(std::sync::Arc::new);
                    ws.git.branches = reading.refs.branches;
                    ws.git.identity = reading.identity;
                    ws.git.history = std::sync::Arc::new(reading.refs.history);
                    ws.git.stashes = std::sync::Arc::new(reading.refs.stashes);
                    ws.restore_root_git_panel_collapse();
                    let _ = ws.apply_submodule_snapshots(reading.submodules, window, cx);
                    ws.refresh_all_editor_gutters(window, cx);
                    ws.refresh_all_editor_blames(window, cx);
                    ws.with_chat(cx, |chat, cx| {
                        chat.bump_chat_changed_files_stats(window, cx);
                    });
                }
                super::merge_conflicts::sync_listed(ws, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Internal mutation runner forwarding target repo, message, kind, rollback summary, and Git closure"
    )]
    pub(super) fn run_git_mutation<F>(
        &mut self,
        repo_root: PathBuf,
        success_msg: String,
        kind: GitMutationKind,
        rollback_summary: Option<RepoSummary>,
        op: F,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) where
        F: FnOnce(GitRepo) -> Result<(), creso_git::GitError> + Send + 'static,
    {
        let job_kind = match kind {
            GitMutationKind::Index => GitUserJobKind::Index,
            GitMutationKind::Branch => GitUserJobKind::Exclusive,
        };
        self.enqueue_git_job(job_kind, window, cx, move |ws, window, cx| {
            let queue_gen = ws.git.queue.generation();
            let repo = (!ws.git_repo_is_busy(cx))
                .then(|| ws.git_repo_for_root(&repo_root))
                .flatten();
            let Some(repo) = repo else {
                if let Some(summary) = rollback_summary {
                    ws.set_git_summary_for_root(&repo_root, summary);
                    cx.notify();
                }
                ws.finish_git_queue_step(queue_gen, window, cx);
                return;
            };

            cx.spawn_in(window, async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { op(repo) })
                    .await;

                let _ = this.update_in(cx, |ws, window, cx| {
                    match result {
                        Ok(()) => {
                            ws.git.clear_active_diff();
                            ws.set_info(success_msg);
                            match kind {
                                GitMutationKind::Index => ws.request_git_refresh(
                                    GitRefreshScope::status_of(repo_root.clone()),
                                    window,
                                    cx,
                                ),
                                GitMutationKind::Branch => ws.refresh_active_project(window, cx),
                            }
                        }
                        Err(err) => {
                            if let Some(summary) = rollback_summary {
                                ws.set_git_summary_for_root(&repo_root, summary);
                            }
                            ws.present_git_error_for_repo(&err, Some(repo_root.clone()), cx);
                            ws.refresh_git_async(window, cx);
                        }
                    }
                    ws.finish_git_queue_step(queue_gen, window, cx);
                    cx.notify();
                });
            })
            .detach();
        });
    }

    pub(crate) fn git_stage_file_async(
        &mut self,
        repo_root: PathBuf,
        rel_path: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.git_stage_paths_async(repo_root, vec![rel_path], window, cx);
    }

    pub(crate) fn git_unstage_file_async(
        &mut self,
        repo_root: PathBuf,
        rel_path: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.git_unstage_paths_async(repo_root, &[rel_path.to_owned()], window, cx);
    }

    pub(crate) fn git_stage_all_async(
        &mut self,
        repo_root: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let rollback = self.change_git_summary_early(&repo_root, optimistically_stage_all, cx);
        self.run_git_mutation(
            repo_root,
            String::from(tr!("git.git_ops.staged_all_changes")),
            GitMutationKind::Index,
            rollback,
            |repo| repo.stage_all(),
            window,
            cx,
        );
    }

    pub(crate) fn git_unstage_all_async(
        &mut self,
        repo_root: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let rollback = self.change_git_summary_early(&repo_root, optimistically_unstage_all, cx);
        self.run_git_mutation(
            repo_root,
            String::from(tr!("git.git_ops.unstaged_all_changes")),
            GitMutationKind::Index,
            rollback,
            |repo| repo.unstage_all(),
            window,
            cx,
        );
    }

    pub(crate) fn confirm_git_discard(
        &mut self,
        repo_root: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(pending) = self.take_pending_discard_for_root(&repo_root) else {
            return;
        };
        let count = pending.items.len();
        let msg = pending.items.first().filter(|_| count == 1).map_or_else(
            || tr!("git.git_ops.discarded_files", count),
            |(path, _)| tr!("git.git_ops.discarded", path),
        );
        let paths: Vec<_> = pending.items.iter().map(|(path, _)| path.clone()).collect();
        if let Some(selected) = self.git_selected_mut_for_root(&repo_root) {
            selected.clear();
        }
        self.run_git_discard_operation(
            repo_root,
            msg,
            &paths,
            move |repo| {
                for (path, untracked) in &pending.items {
                    repo.discard_file(path, *untracked)?;
                }
                Ok(())
            },
            window,
            cx,
        );
    }

    pub(crate) fn git_delete_branch_async(
        &mut self,
        repo_root: PathBuf,
        branch: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let msg = tr!("git.git_ops.deleted_branch", branch);
        self.run_git_mutation(
            repo_root,
            msg,
            GitMutationKind::Branch,
            None,
            move |repo| repo.delete_branch(&branch, false),
            window,
            cx,
        );
    }

    pub(crate) fn git_delete_remote_branch_async(
        &mut self,
        repo_root: PathBuf,
        remote_branch: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let msg = tr!("git.git_ops.deleted_remote_branch", remote_branch);
        self.run_git_mutation(
            repo_root,
            msg,
            GitMutationKind::Branch,
            None,
            move |repo| repo.delete_remote_branch(&remote_branch),
            window,
            cx,
        );
    }

    pub(crate) fn git_merge_branch_async(
        &mut self,
        repo_root: PathBuf,
        branch: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let msg = tr!("git.git_ops.merged", branch);
        self.run_git_file_operation(
            repo_root,
            msg,
            move |repo| repo.merge_branch(&branch).map(|_| ()),
            window,
            cx,
        );
    }

    pub(crate) fn git_merge_into_branch_async(
        &mut self,
        repo_root: PathBuf,
        source: String,
        destination: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let source_label = source
            .strip_prefix("refs/heads/")
            .or_else(|| source.strip_prefix("refs/remotes/"))
            .unwrap_or(&source);
        self.run_git_file_operation(
            repo_root,
            tr!("git.git_ops.merged_into", source_label, destination),
            move |repo| repo.merge_into_branch(&source, &destination).map(|_| ()),
            window,
            cx,
        );
    }

    pub(crate) fn git_rebase_onto_async(
        &mut self,
        repo_root: PathBuf,
        onto: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let msg = tr!("git.git_ops.rebased_onto", onto);
        self.run_git_file_operation(
            repo_root,
            msg,
            move |repo| repo.rebase_onto(&onto).map(|_| ()),
            window,
            cx,
        );
    }

    pub(crate) fn git_abort_operation_async(
        &mut self,
        repo_root: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let in_rebase = self
            .git_summary_for_root(&repo_root)
            .is_some_and(|s| s.in_rebase);
        if in_rebase {
            self.run_git_file_operation(
                repo_root,
                String::from(tr!("git.git_ops.rebase_aborted")),
                |repo| repo.abort_rebase(),
                window,
                cx,
            );
        } else {
            self.run_git_file_operation(
                repo_root,
                String::from(tr!("git.git_ops.merge_aborted")),
                |repo| repo.abort_merge(),
                window,
                cx,
            );
        }
    }

    pub(crate) fn git_continue_rebase_async(
        &mut self,
        repo_root: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.run_git_file_operation(
            repo_root,
            String::from(tr!("git.git_ops.rebase_continued")),
            |repo| repo.continue_rebase().map(|_| ()),
            window,
            cx,
        );
    }

    pub(crate) fn git_continue_merge_async(
        &mut self,
        repo_root: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.run_git_file_operation(
            repo_root,
            String::from(tr!("git.git_ops.merge_committed")),
            |repo| repo.continue_merge().map(|_| ()),
            window,
            cx,
        );
    }

    pub(crate) fn git_stash_push_async(
        &mut self,
        repo_root: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.git_stash_push_options_async(repo_root, StashOptions::default(), window, cx);
    }

    pub(crate) fn git_stash_push_options_async(
        &mut self,
        repo_root: PathBuf,
        options: StashOptions,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.run_git_file_operation(
            repo_root,
            String::from(tr!("git.git_ops.stashed_changes")),
            move |repo| repo.stash_push_with(&options),
            window,
            cx,
        );
    }

    pub(crate) fn git_stash_pop_async(
        &mut self,
        repo_root: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.run_git_file_operation(
            repo_root,
            String::from(tr!("git.git_ops.restored_stash")),
            |repo| repo.stash_pop(),
            window,
            cx,
        );
    }

    pub(crate) fn git_stash_apply_async(
        &mut self,
        repo_root: PathBuf,
        index: u32,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let msg = tr!("git.git_ops.applied_stash", index);
        self.run_git_file_operation(
            repo_root,
            msg,
            move |repo| repo.stash_apply(index),
            window,
            cx,
        );
    }

    pub(crate) fn confirm_git_stash_drop(
        &self,
        repo_root: PathBuf,
        entry: StashEntry,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.has_git_repo(&repo_root) {
            return;
        }
        let detail = tr!(
            "git.git_ops.drop_stash_detail",
            stash = format_args!("stash@{{{}}}", entry.index),
            message = entry.message
        );
        let answer =
            crate::modals::ConfirmDialog::new("drop-stash", tr!("git.git_ops.drop_this_stash"))
                .detail(detail)
                .secondary(tr!("common.cancel"))
                .danger(tr!("git.git_ops.drop_stash"))
                .open(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Some(1) {
                return;
            }
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.has_git_repo(&repo_root) {
                    ws.run_git_panel_operation(
                        repo_root,
                        tr!("git.git_ops.dropping_stash"),
                        tr!("git.git_ops.dropped_stash", index = entry.index),
                        None,
                        move |repo| repo.stash_drop_confirmed(&entry),
                        window,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    /// Asks before undoing a commit that is already pushed, then undoes it locally.
    pub(super) fn confirm_undo_pushed_commit(
        &self,
        repo_root: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.has_git_repo(&repo_root) {
            return;
        }
        let answer =
            crate::modals::ConfirmDialog::new("undo-pushed-commit", UNDO_PUSHED_TITLE.text())
                .detail(UNDO_PUSHED_DETAIL.text())
                .secondary(tr!("common.cancel"))
                .danger(tr!("git.git_ops.undo_commit"))
                .open(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Some(1) {
                return;
            }
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.has_git_repo(&repo_root) {
                    ws.git_undo_last_commit_async(repo_root, true, window, cx);
                }
            });
        })
        .detach();
    }
}

const UNDO_PUSHED_TITLE: creso_i18n::Key = tr_key!("git.git_ops.undo_a_pushed_commit");

const UNDO_PUSHED_DETAIL: creso_i18n::Key = tr_key!("git.git_ops.the_last_commit_is_removed_from");
