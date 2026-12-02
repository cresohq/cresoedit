//! Git mutations, serialized operation queue dispatch, and background status/fetch refresh.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use creso_git::{GitErrorCode, GitRepo, RepoSummary, StashEntry, StashOptions};
use gpui_kit::{Context, Window};
use tracing::{debug, warn};

use super::CresoWorkspace;
use super::git_queue::QueueDispatch;
use super::git_selection::ordered_git_keys;
use super::git_submodules::collect_submodule_snapshots;
use crate::git_panel::{GitChangeKey, GitOperationStatus, SidebarTab};

/// Queued user-initiated Git action awaiting execution in [`super::git_queue::GitOpQueue`].
pub(crate) type GitQueuedJob =
    Box<dyn FnOnce(&mut CresoWorkspace, &mut Window, &mut Context<'_, CresoWorkspace>)>;

const GIT_AUTO_REFRESH_TICK: Duration = Duration::from_secs(2);
const GIT_STATUS_REFRESH_FOCUSED: Duration = Duration::from_secs(2);
const GIT_STATUS_REFRESH_VISIBLE: Duration = Duration::from_secs(8);
const GIT_FETCH_REFRESH_FOCUSED: Duration = Duration::from_secs(20);
const GIT_FETCH_REFRESH_VISIBLE: Duration = Duration::from_secs(60);
/// Infrequent `fetch --all` so the branch picker can show ahead/behind for non-current branches
/// without the previous every-20s full-remote hammering.
const GIT_FULL_FETCH_REFRESH: Duration = Duration::from_mins(5);
const GIT_BACKGROUND_FETCH_TIMEOUT: Duration = Duration::from_secs(15);
const GIT_BACKGROUND_FULL_FETCH_TIMEOUT: Duration = Duration::from_secs(30);

/// How much of the remotes a background refresh should pull.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GitRemoteFetchScope {
    /// Current branch upstream only (cheap, frequent).
    Upstream,
    /// All remotes with prune (branch-list freshness).
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GitAutoRefreshPolicy {
    status_interval: Duration,
    fetch_interval: Option<Duration>,
}

fn log_automatic_fetch_failure(err: &creso_git::GitError) {
    if err.code() == GitErrorCode::CaseInsensitiveRefConflict {
        debug!(?err, "Automatic git fetch hit case-conflicting remote refs");
    } else {
        warn!(?err, "Automatic git fetch failed");
    }
}

fn git_auto_refresh_policy(
    git_visible: bool,
    git_focused: bool,
    has_upstream: bool,
) -> Option<GitAutoRefreshPolicy> {
    if !git_visible {
        return None;
    }

    Some(GitAutoRefreshPolicy {
        status_interval: if git_focused {
            GIT_STATUS_REFRESH_FOCUSED
        } else {
            GIT_STATUS_REFRESH_VISIBLE
        },
        fetch_interval: has_upstream.then_some(if git_focused {
            GIT_FETCH_REFRESH_FOCUSED
        } else {
            GIT_FETCH_REFRESH_VISIBLE
        }),
    })
}

impl CresoWorkspace {
    /// Enqueues a user-initiated Git action so it never races with background auto-fetch or
    /// another Git command.
    pub(super) fn enqueue_git_user_job(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
        job: impl FnOnce(&mut Self, &mut Window, &mut Context<'_, Self>) + 'static,
    ) {
        match self.git_queue.enqueue_user(Box::new(job)) {
            QueueDispatch::RunUser(job) => {
                self.clear_queued_git_statuses();
                job(self, window, cx);
            }
            QueueDispatch::RunRefresh => {
                self.clear_queued_git_statuses();
                self.spawn_git_status_refresh(window, cx);
            }
            QueueDispatch::Idle => {
                if !self
                    .git_operation_status
                    .as_ref()
                    .is_some_and(GitOperationStatus::is_busy)
                {
                    self.git_operation_status =
                        Some(GitOperationStatus::Queued("Waiting for Git…"));
                    cx.notify();
                }
            }
        }
    }

    /// Marks the currently active Git queue step complete and dispatches the next queued job
    /// (or coalesced status refresh).
    pub(super) fn finish_git_queue_step(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.clear_queued_git_statuses();
        match self.git_queue.finish_active() {
            QueueDispatch::RunUser(job) => job(self, window, cx),
            QueueDispatch::RunRefresh => self.spawn_git_status_refresh(window, cx),
            QueueDispatch::Idle => {}
        }
    }

    pub(super) fn schedule_git_auto_refresh(window: &Window, cx: &Context<'_, Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let now = Instant::now();
            let mut last_status_refresh =
                now.checked_sub(GIT_STATUS_REFRESH_VISIBLE).unwrap_or(now);
            let mut last_fetch_refresh = now.checked_sub(GIT_FETCH_REFRESH_VISIBLE).unwrap_or(now);
            // Start eligible for a full fetch shortly after open so the branch list is not stuck
            // on a cold cache until the first 5-minute tick.
            let mut last_full_fetch_refresh =
                now.checked_sub(GIT_FULL_FETCH_REFRESH).unwrap_or(now);
            let mut was_focused = false;

            loop {
                cx.background_executor().timer(GIT_AUTO_REFRESH_TICK).await;
                let state = this.update_in(cx, |ws, window, cx| {
                    let git_visible =
                        ws.config.sidebar_visible && ws.sidebar_tab == SidebarTab::Git;
                    let git_focused = git_visible && ws.sidebar_focus_handle.is_focused(window);
                    let has_upstream = ws.any_git_repo_has_upstream();
                    let policy = git_auto_refresh_policy(git_visible, git_focused, has_upstream);
                    let busy = ws.git_repo_is_busy(cx)
                        || ws.git_queue.is_busy()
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
                    let should_full_fetch =
                        last_full_fetch_refresh.elapsed() >= GIT_FULL_FETCH_REFRESH;
                    let should_upstream_fetch = !should_full_fetch
                        && policy
                            .fetch_interval
                            .is_some_and(|interval| last_fetch_refresh.elapsed() >= interval);
                    let should_fetch = should_full_fetch || should_upstream_fetch;
                    let should_refresh = should_fetch
                        || focus_refresh
                        || last_status_refresh.elapsed() >= policy.status_interval;

                    if should_full_fetch {
                        ws.refresh_git_with_remote_async(GitRemoteFetchScope::All, window, cx);
                    } else if should_upstream_fetch {
                        ws.refresh_git_with_remote_async(GitRemoteFetchScope::Upstream, window, cx);
                    } else if should_refresh {
                        ws.refresh_git_async(window, cx);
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
                    last_status_refresh = Instant::now();
                }
                if fetched {
                    last_fetch_refresh = Instant::now();
                }
                if full_fetched {
                    last_full_fetch_refresh = Instant::now();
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
        let previous_repo = self.git_repo.take();
        self.git_discover_epoch = self.git_discover_epoch.wrapping_add(1).max(1);
        let discover_epoch = self.git_discover_epoch;
        self.git_summary = None;
        self.git_branches.clear();
        self.git_submodules.clear();
        self.git_commit_history_nav.clear();
        self.git_context_menu_repo = None;
        self.git_panel_collapse = crate::git_panel::GitPanelCollapseState::default();
        self.git_queue.clear();
        self.git_operation_status = None;
        self.git_identity = None;
        self.git_history.clear();
        self.git_stashes.clear();

        let project_root = root_path.to_path_buf();
        let probe_path = project_root.clone();
        let profiles = self.config.git_profiles.clone();
        let bindings = self.config.git_profile_bindings.clone();

        cx.spawn_in(window, async move |this, cx| {
            let discovered = cx
                .background_executor()
                .spawn(async move {
                    let repo = GitRepo::discover(&probe_path).ok()?;
                    let root_key = repo.root().to_string_lossy().to_string();
                    if let Some(profile) = bindings
                        .get(&root_key)
                        .and_then(|id| profiles.iter().find(|p| p.id == *id))
                    {
                        let _ = repo.set_local_identity(&profile.name, &profile.email);
                    }
                    let summary = repo.status().ok();
                    let branches = repo.branches().unwrap_or_default();
                    let identity = repo.identity().ok();
                    let history = repo.log_graph(80).unwrap_or_default();
                    let stashes = repo.stash_list().unwrap_or_default();
                    let submodules = collect_submodule_snapshots(
                        &repo,
                        summary.as_ref(),
                        false,
                        &profiles,
                        &bindings,
                    );
                    Some((
                        repo, summary, branches, identity, history, stashes, submodules,
                    ))
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.git_discover_epoch != discover_epoch {
                    // A newer discovery replaced this one.
                    return;
                }
                ws.git_discover_epoch = 0;
                if ws.project_tree.as_ref().map(|tree| &tree.root_path) != Some(&project_root) {
                    return;
                }
                if let Some((repo, summary, branches, identity, history, stashes, submodules)) =
                    discovered
                {
                    if previous_repo
                        .as_ref()
                        .is_none_or(|old| old.root() != repo.root())
                    {
                        ws.git_commit_input = Self::create_git_commit_input(window, cx);
                    }
                    ws.git_repo = Some(repo);
                    ws.git_summary = summary;
                    ws.git_branches = branches;
                    ws.git_identity = identity;
                    ws.git_history = history;
                    ws.git_stashes = stashes;
                    ws.restore_root_git_panel_collapse();
                    ws.apply_submodule_snapshots(submodules, window, cx);
                    ws.refresh_all_editor_gutters(window, cx);
                    ws.refresh_all_editor_blames(window, cx);
                    ws.bump_chat_changed_files_stats(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn refresh_git_with_remote_async(
        &mut self,
        scope: GitRemoteFetchScope,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let Some(repo) = self.git_repo.clone() else {
            return;
        };
        if !self.git_queue.try_start_background() {
            return;
        }

        let root = repo.root().to_path_buf();
        let root_has_upstream = self
            .git_summary
            .as_ref()
            .is_some_and(|summary| summary.upstream.is_some());
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let fetch = match scope {
                        GitRemoteFetchScope::All => {
                            repo.fetch_all_background(GIT_BACKGROUND_FULL_FETCH_TIMEOUT)
                        }
                        GitRemoteFetchScope::Upstream if root_has_upstream => {
                            repo.fetch_background(GIT_BACKGROUND_FETCH_TIMEOUT)
                        }
                        GitRemoteFetchScope::Upstream => Ok(()),
                    };
                    let summary = repo.status();
                    let branches = repo.branches().unwrap_or_default();
                    let identity = repo.identity().ok();
                    let history = repo.log_graph(80).unwrap_or_default();
                    let stashes = repo.stash_list().unwrap_or_default();
                    let submodules = collect_submodule_snapshots(
                        &repo,
                        summary.as_ref().ok(),
                        true,
                        &[],
                        &BTreeMap::new(),
                    );
                    (
                        fetch, summary, branches, identity, history, stashes, submodules,
                    )
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.git_repo.as_ref().is_some_and(|repo| repo.root() == root) {
                    if let Err(err) = &result.0 {
                        log_automatic_fetch_failure(err);
                    }
                    if let Ok(summary) = result.1 {
                        let valid: HashSet<GitChangeKey> =
                            ordered_git_keys(&summary).into_iter().collect();
                        ws.git_selected.retain(|key| valid.contains(key));
                        ws.git_summary = Some(summary);
                    }
                    ws.git_branches = result.2;
                    ws.git_identity = result.3;
                    ws.git_history = result.4;
                    ws.git_stashes = result.5;
                    ws.apply_submodule_snapshots(result.6, window, cx);
                    ws.refresh_all_editor_gutters(window, cx);
                    ws.refresh_all_editor_blames(window, cx);
                    ws.bump_chat_changed_files_stats(window, cx);
                    cx.notify();
                }
                ws.finish_git_queue_step(window, cx);
            });
        })
        .detach();
    }

    /// Full remote refresh for the branch picker (root or submodule).
    pub(crate) fn refresh_repo_remotes_for_branch_picker_async(
        &mut self,
        repo_root: PathBuf,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        self.refresh_repo_remotes_async(repo_root, GitRemoteFetchScope::All, window, cx);
    }

    /// Fetches remotes for one repository (root or submodule) and refreshes its branch list.
    ///
    /// Used when opening the branch picker so ahead/behind markers are current without waiting for
    /// the infrequent full-fetch timer.
    fn refresh_repo_remotes_async(
        &mut self,
        repo_root: PathBuf,
        scope: GitRemoteFetchScope,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let Some(repo) = self.git_repo_for_root(&repo_root) else {
            return;
        };
        if !self.git_queue.try_start_background() {
            return;
        }

        let has_upstream = self
            .git_summary_for_root(&repo_root)
            .is_some_and(|summary| summary.upstream.is_some());
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let fetch = match scope {
                        GitRemoteFetchScope::All => {
                            repo.fetch_all_background(GIT_BACKGROUND_FULL_FETCH_TIMEOUT)
                        }
                        GitRemoteFetchScope::Upstream if has_upstream => {
                            repo.fetch_background(GIT_BACKGROUND_FETCH_TIMEOUT)
                        }
                        GitRemoteFetchScope::Upstream => Ok(()),
                    };
                    let summary = repo.status();
                    let branches = repo.branches().unwrap_or_default();
                    (fetch, summary, branches)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.has_git_repo(&repo_root) {
                    if let Err(err) = &result.0 {
                        log_automatic_fetch_failure(err);
                    }
                    if let Ok(summary) = result.1 {
                        if ws.is_root_git_repo(&repo_root) {
                            let valid: HashSet<GitChangeKey> =
                                ordered_git_keys(&summary).into_iter().collect();
                            ws.git_selected.retain(|key| valid.contains(key));
                        }
                        ws.set_git_summary_for_root(&repo_root, summary);
                    }
                    if ws.is_root_git_repo(&repo_root) {
                        ws.git_branches = result.2;
                    } else if let Some(sub) = ws
                        .git_submodules
                        .iter_mut()
                        .find(|sub| sub.repo.root() == repo_root)
                    {
                        sub.branches = result.2;
                    }
                    cx.notify();
                }
                ws.finish_git_queue_step(window, cx);
            });
        })
        .detach();
    }

    pub(crate) fn refresh_git_async(&mut self, window: &Window, cx: &Context<'_, Self>) {
        if self.git_repo.is_none() {
            return;
        }
        if !self.git_queue.request_refresh() {
            return;
        }
        self.spawn_git_status_refresh(window, cx);
    }

    fn spawn_git_status_refresh(&self, window: &Window, cx: &Context<'_, Self>) {
        let Some(repo) = self.git_repo.clone() else {
            return;
        };

        let root = repo.root().to_path_buf();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let summary = repo.status();
                    let branches = repo.branches().unwrap_or_default();
                    let identity = repo.identity().ok();
                    let history = repo.log_graph(80).unwrap_or_default();
                    let stashes = repo.stash_list().unwrap_or_default();
                    let submodules = collect_submodule_snapshots(
                        &repo,
                        summary.as_ref().ok(),
                        false,
                        &[],
                        &BTreeMap::new(),
                    );
                    (summary, branches, identity, history, stashes, submodules)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.git_repo.as_ref().is_some_and(|repo| repo.root() == root) {
                    if let Ok(summary) = result.0 {
                        let valid: HashSet<GitChangeKey> =
                            ordered_git_keys(&summary).into_iter().collect();
                        ws.git_selected.retain(|key| valid.contains(key));
                        ws.git_summary = Some(summary);
                    }
                    ws.git_branches = result.1;
                    ws.git_identity = result.2;
                    ws.git_history = result.3;
                    ws.git_stashes = result.4;
                    ws.apply_submodule_snapshots(result.5, window, cx);
                    ws.refresh_all_editor_gutters(window, cx);
                    ws.refresh_all_editor_blames(window, cx);
                    ws.bump_chat_changed_files_stats(window, cx);
                    cx.notify();
                }
                ws.finish_git_queue_step(window, cx);
            });
        })
        .detach();
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Internal mutation runner forwarding target repo, message, refresh flags, rollback summary, and Git closure"
    )]
    pub(super) fn run_git_mutation<F>(
        &mut self,
        repo_root: PathBuf,
        success_msg: String,
        clear_diff: bool,
        reload_tree: bool,
        rollback_summary: Option<RepoSummary>,
        op: F,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) where
        F: FnOnce(GitRepo) -> Result<(), creso_git::GitError> + Send + 'static,
    {
        self.enqueue_git_user_job(window, cx, move |ws, window, cx| {
            let Some(repo) = ws.git_repo_for_root(&repo_root) else {
                if let Some(summary) = rollback_summary {
                    ws.set_git_summary_for_root(&repo_root, summary);
                    cx.notify();
                }
                ws.finish_git_queue_step(window, cx);
                return;
            };
            if ws.git_repo_is_busy(cx) {
                if let Some(summary) = rollback_summary {
                    ws.set_git_summary_for_root(&repo_root, summary);
                    cx.notify();
                }
                ws.finish_git_queue_step(window, cx);
                return;
            }

            cx.spawn_in(window, async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { op(repo) })
                    .await;

                let _ = this.update_in(cx, |ws, window, cx| {
                    match result {
                        Ok(()) => {
                            if clear_diff {
                                ws.active_diff = None;
                            }
                            ws.set_info(success_msg);
                            if reload_tree {
                                ws.refresh_active_project(window, cx);
                            } else {
                                ws.refresh_git_async(window, cx);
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
                    ws.finish_git_queue_step(window, cx);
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
        let msg = format!("Staged: {rel_path}");
        let paths = vec![rel_path.clone()];
        let rollback = self.apply_optimistic_stage(&repo_root, &paths, cx);
        self.run_git_mutation(
            repo_root,
            msg,
            true,
            false,
            rollback,
            move |repo| repo.stage_file(&rel_path),
            window,
            cx,
        );
    }

    pub(crate) fn git_unstage_file_async(
        &mut self,
        repo_root: PathBuf,
        rel_path: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let msg = format!("Unstaged: {rel_path}");
        let paths = vec![rel_path.clone()];
        let rollback = self.apply_optimistic_unstage(&repo_root, &paths, cx);
        self.run_git_mutation(
            repo_root,
            msg,
            true,
            false,
            rollback,
            move |repo| repo.unstage_file(&rel_path),
            window,
            cx,
        );
    }

    pub(crate) fn git_stage_all_async(
        &mut self,
        repo_root: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let rollback = self.apply_optimistic_stage_all(&repo_root, cx);
        self.run_git_mutation(
            repo_root,
            String::from("Staged all changes"),
            true,
            false,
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
        let rollback = self.apply_optimistic_unstage_all(&repo_root, cx);
        self.run_git_mutation(
            repo_root,
            String::from("Unstaged all changes"),
            true,
            false,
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
            || format!("Discarded {count} files"),
            |(path, _)| format!("Discarded: {path}"),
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
        let msg = format!("Deleted branch “{branch}”");
        self.run_git_mutation(
            repo_root,
            msg,
            true,
            true,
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
        let msg = format!("Deleted remote branch “{remote_branch}”");
        self.run_git_mutation(
            repo_root,
            msg,
            true,
            true,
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
        let msg = format!("Merged “{branch}”");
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
            format!("Merged “{source_label}” into “{destination}”"),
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
        let msg = format!("Rebased onto “{onto}”");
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
                String::from("Rebase aborted"),
                |repo| repo.abort_rebase(),
                window,
                cx,
            );
        } else {
            self.run_git_file_operation(
                repo_root,
                String::from("Merge aborted"),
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
            String::from("Rebase continued"),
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
            String::from("Merge committed"),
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
            String::from("Stashed changes"),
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
            String::from("Restored stash"),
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
        let msg = format!("Applied stash@{{{index}}}");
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
        let detail = format!(
            "stash@{{{}}} · {}\nThis removes the saved entry from the stash list.",
            entry.index, entry.message
        );
        let answer = window.prompt(
            gpui_kit::PromptLevel::Warning,
            "Drop this stash?",
            Some(&detail),
            &["Cancel", "Drop Stash"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if !matches!(answer.await, Ok(1)) {
                return;
            }
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.has_git_repo(&repo_root) {
                    ws.run_git_panel_operation(
                        repo_root,
                        "Dropping stash…",
                        format!("Dropped stash@{{{}}}", entry.index),
                        false,
                        move |repo| repo.stash_drop_confirmed(&entry),
                        window,
                        cx,
                    );
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        GIT_FETCH_REFRESH_FOCUSED, GIT_FETCH_REFRESH_VISIBLE, GIT_FULL_FETCH_REFRESH,
        GIT_STATUS_REFRESH_FOCUSED, GIT_STATUS_REFRESH_VISIBLE, git_auto_refresh_policy,
    };

    #[test]
    fn full_fetch_refresh_is_much_slower_than_upstream_fetch() {
        assert!(GIT_FULL_FETCH_REFRESH > GIT_FETCH_REFRESH_FOCUSED);
        assert!(GIT_FULL_FETCH_REFRESH >= std::time::Duration::from_mins(5));
    }

    #[test]
    fn auto_refresh_policy_prefers_fastest_cadence_when_git_is_focused() {
        assert_eq!(
            git_auto_refresh_policy(true, true, true)
                .map(|policy| { (policy.status_interval, policy.fetch_interval) }),
            Some((GIT_STATUS_REFRESH_FOCUSED, Some(GIT_FETCH_REFRESH_FOCUSED)))
        );
    }

    #[test]
    fn auto_refresh_policy_skips_fetch_without_upstream() {
        assert_eq!(
            git_auto_refresh_policy(true, false, false)
                .map(|policy| { (policy.status_interval, policy.fetch_interval) }),
            Some((GIT_STATUS_REFRESH_VISIBLE, None))
        );
    }

    #[test]
    fn auto_refresh_policy_is_disabled_when_git_tab_is_hidden() {
        assert_eq!(git_auto_refresh_policy(false, true, true), None);
        assert_eq!(
            git_auto_refresh_policy(true, false, true).map(|policy| policy.fetch_interval),
            Some(Some(GIT_FETCH_REFRESH_VISIBLE))
        );
    }
}
