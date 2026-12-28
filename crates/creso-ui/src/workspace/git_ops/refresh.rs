//! Git operation queue dispatch and change-gated refreshes: full, status-only (after stage /
//! unstage), and automatic network fetches that run outside the operation slot.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;

use creso_git::{GitRepo, RefsOverview};
use gpui_kit::{Context, Window};

use super::remote_fetch::{
    GIT_BACKGROUND_FETCH_TIMEOUT, GIT_BACKGROUND_FULL_FETCH_TIMEOUT, fetch_submodule_remote,
    log_automatic_fetch_failure,
};
use super::{GitQueuedJob, GitReading, GitRemoteFetchScope, report_problem};
use crate::git_panel::{GitChangeKey, GitOperationStatus};
use crate::workspace::CresoWorkspace;
use crate::workspace::git_queue::{GitRefreshScope, GitUserJobKind, QueueDispatch};
use crate::workspace::git_selection::ordered_git_keys;
use crate::workspace::merge_conflicts;

impl CresoWorkspace {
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
        if !self.git.queue.try_start_background() {
            return;
        }
        let queue_gen = self.git.queue.generation();

        let epoch = self.git.queue.snapshot_epoch();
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
                    let branches = repo.branches();
                    (fetch, summary, branches)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if let Err(err) = &result.0
                    && ws.has_git_repo(&repo_root)
                {
                    log_automatic_fetch_failure(err);
                }
                if ws.has_git_repo(&repo_root) && !ws.git.queue.is_snapshot_current(epoch) {
                    // A stage or unstage clicked meanwhile must not be rolled back by this
                    // snapshot; reload everything once the queued actions are done instead.
                    ws.request_git_refresh(GitRefreshScope::Full, window, cx);
                } else if ws.has_git_repo(&repo_root) {
                    let mut changed = false;
                    if let Ok(summary) = result.1
                        && ws.git_summary_for_root(&repo_root) != Some(&summary)
                    {
                        changed = true;
                        if ws.is_root_git_repo(&repo_root) {
                            let valid: HashSet<GitChangeKey> =
                                ordered_git_keys(&summary).into_iter().collect();
                            ws.git.selected.retain(|key| valid.contains(key));
                        }
                        ws.set_git_summary_for_root(&repo_root, summary);
                    }
                    // The list shown now stays when the new one cannot be read.
                    let branches = result
                        .2
                        .inspect_err(|err| tracing::warn!(%err, "Could not list the branches"))
                        .ok();
                    if ws.is_root_git_repo(&repo_root) {
                        if let Some(branches) = branches
                            && ws.git.branches != branches
                        {
                            ws.git.branches = branches;
                            changed = true;
                        }
                    } else if let Some(sub) = ws
                        .git
                        .submodules
                        .iter_mut()
                        .find(|sub| sub.repo.root() == repo_root)
                        && let Some(branches) = branches
                        && sub.branches != branches
                    {
                        sub.branches = branches;
                        changed = true;
                    }
                    if changed {
                        merge_conflicts::sync_listed(ws, window, cx);
                        cx.notify();
                    }
                }
                ws.finish_git_queue_step(queue_gen, window, cx);
            });
        })
        .detach();
    }

    pub(crate) fn refresh_git_async(&mut self, window: &Window, cx: &Context<'_, Self>) {
        self.request_git_refresh(GitRefreshScope::Full, window, cx);
    }

    /// Runs `scope` now when the queue is idle, or coalesces it into the follow-up refresh.
    pub(crate) fn request_git_refresh(
        &mut self,
        scope: GitRefreshScope,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        if self.git.repo.is_none() {
            super::untrusted::recheck(self, window, cx);
            return;
        }
        if let Some(scope) = self.git.queue.request_refresh(scope) {
            self.spawn_git_refresh(scope, window, cx);
        }
    }

    /// Starts a refresh that already holds the queue slot.
    pub(super) fn spawn_git_refresh(
        &self,
        scope: GitRefreshScope,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        match scope {
            GitRefreshScope::Full => self.spawn_git_status_refresh(None, window, cx),
            GitRefreshScope::Files(files) => {
                self.spawn_git_status_refresh(Some(files), window, cx);
            }
            GitRefreshScope::Status(roots) => self.spawn_git_status_only_refresh(roots, window, cx),
        }
    }

    /// Reloads everything the Git panel shows. With `changed`, only these files were written
    /// since the last refresh.
    fn spawn_git_status_refresh(
        &self,
        changed: Option<BTreeSet<PathBuf>>,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let queue_gen = self.git.queue.generation();
        let Some(repo) = self.git.repo.clone() else {
            cx.spawn_in(window, async move |this, cx| {
                let _ = this.update_in(cx, |ws, window, cx| {
                    ws.finish_git_queue_step(queue_gen, window, cx);
                });
            })
            .detach();
            return;
        };
        let epoch = self.git.queue.snapshot_epoch();
        let changed = changed.zip(super::file_changes::watched_root(self));

        let root = repo.root().to_path_buf();
        let known_submodules: Vec<GitRepo> = self
            .git
            .submodules
            .iter()
            .map(|sub| sub.repo.clone())
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            let reading = cx
                .background_executor()
                .spawn(async move {
                    let summary = changed.map_or_else(
                        || repo.status(),
                        |(files, watched)| repo.status_after_changes(&watched, &files),
                    );
                    GitReading::complete(&repo, summary, &[], &BTreeMap::new(), &known_submodules)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                // Dropped when a user action started meanwhile: it predates that action's
                // optimistic update, and the action queues its own refresh.
                let same_repo = ws.git.repo.as_ref().is_some_and(|repo| repo.root() == root);
                if same_repo && !ws.git.queue.is_snapshot_current(epoch) {
                    // Reload branches, history and stashes after the queued actions instead.
                    ws.request_git_refresh(GitRefreshScope::Full, window, cx);
                } else if same_repo {
                    ws.apply_git_refresh_result(reading, window, cx);
                }
                ws.finish_git_queue_step(queue_gen, window, cx);
            });
        })
        .detach();
    }

    fn apply_git_refresh_result(
        &mut self,
        mut reading: GitReading,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let told = report_problem(self, reading.problem.as_deref());
        reading.keep_shown(&self.git);
        let GitReading {
            summary,
            identity,
            submodules,
            refs:
                RefsOverview {
                    branches,
                    history,
                    stashes,
                    ..
                },
            ..
        } = reading;
        let prev_head = self.git.history.first().map(|c| c.hash.clone());
        let next_head = history.first().map(|c| c.hash.as_str());
        let mut head_changed = prev_head.as_deref() != next_head;
        let mut summary_changed = false;
        if let Some(summary) = summary {
            if self.git.summary.as_ref().map(|s| s.branch.as_str()) != Some(summary.branch.as_str())
            {
                head_changed = true;
            }
            if self.git.summary.as_deref() != Some(&summary) {
                summary_changed = true;
                let valid: HashSet<GitChangeKey> = ordered_git_keys(&summary).into_iter().collect();
                self.git.selected.retain(|key| valid.contains(key));
                self.git.summary = Some(std::sync::Arc::new(summary));
            }
        }
        let history_changed = *self.git.history != history;
        let stashes_changed = *self.git.stashes != stashes;
        let meta_changed = self.git.branches != branches
            || self.git.identity != identity
            || history_changed
            || stashes_changed;
        self.git.branches = branches;
        self.git.identity = identity;
        // Replaced only on change: the Git panel redraws when these pointers change.
        if history_changed {
            self.git.history = std::sync::Arc::new(history);
        }
        if stashes_changed {
            self.git.stashes = std::sync::Arc::new(stashes);
        }
        let (sub_changed, sub_head_changed) =
            self.apply_submodule_snapshots(submodules, window, cx);
        if head_changed || sub_head_changed {
            self.refresh_all_editor_gutters(window, cx);
            self.refresh_all_editor_blames(window, cx);
        }
        if summary_changed || sub_changed {
            self.bump_chat_changed_files_stats(window, cx);
        }
        if told || summary_changed || meta_changed || sub_changed {
            merge_conflicts::sync_listed(self, window, cx);
            cx.notify();
        }
    }

    /// Enqueues a user-initiated Git action so it never races with background auto-fetch or
    /// another Git command.
    pub(in crate::workspace) fn enqueue_git_user_job(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
        job: impl FnOnce(&mut Self, &mut Window, &mut Context<'_, Self>) + 'static,
    ) {
        self.enqueue_git_job(GitUserJobKind::Exclusive, window, cx, job);
    }

    pub(super) fn enqueue_git_job(
        &mut self,
        kind: GitUserJobKind,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
        job: impl FnOnce(&mut Self, &mut Window, &mut Context<'_, Self>) + 'static,
    ) {
        match self.git.queue.enqueue_user(kind, Box::new(job)) {
            QueueDispatch::Idle => {
                if !self
                    .git
                    .operation_status
                    .as_ref()
                    .is_some_and(GitOperationStatus::is_busy)
                {
                    self.git.operation_status = Some(GitOperationStatus::Queued(tr!(
                        "git.refresh.waiting_for_git"
                    )));
                    cx.notify();
                }
            }
            dispatch => self.run_git_dispatch(dispatch, window, cx),
        }
    }

    fn run_git_dispatch(
        &mut self,
        dispatch: QueueDispatch<GitQueuedJob>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match dispatch {
            QueueDispatch::RunUser(job) => {
                self.clear_queued_git_statuses();
                job(self, window, cx);
            }
            QueueDispatch::RunRefresh(scope) => {
                self.clear_queued_git_statuses();
                self.spawn_git_refresh(scope, window, cx);
            }
            QueueDispatch::Idle => {}
        }
    }

    /// Marks the currently active Git queue step complete and dispatches the next queued job
    /// (or coalesced status refresh). Ignores completions from before a project switch.
    pub(in crate::workspace) fn finish_git_queue_step(
        &mut self,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if generation != self.git.queue.generation() {
            return;
        }
        self.git.remote_cancel = None;
        let dispatch = self.git.queue.finish_active(generation);
        self.run_git_dispatch(dispatch, window, cx);
    }

    /// Ends a background network fetch and dispatches what waited for it.
    pub(super) fn finish_git_remote_fetch(
        &mut self,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let dispatch = self.git.queue.finish_remote_fetch(generation);
        self.run_git_dispatch(dispatch, window, cx);
    }

    /// Reloads only the status of `roots` (root repository or submodules). Holds the queue slot.
    pub(super) fn spawn_git_status_only_refresh(
        &self,
        roots: BTreeSet<PathBuf>,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let queue_gen = self.git.queue.generation();
        let epoch = self.git.queue.snapshot_epoch();
        let repos: Vec<_> = roots
            .iter()
            .cloned()
            .filter_map(|root| self.git_repo_for_root(&root).map(|repo| (root, repo)))
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    repos
                        .into_iter()
                        .map(|(root, repo)| repo.status().map(|summary| (root, summary)))
                        .collect::<Vec<_>>()
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                // Dropped when another stage / unstage started meanwhile, so its optimistic rows
                // do not jump back; re-requested so it runs after the queued actions.
                if ws.git.queue.is_snapshot_current(epoch) {
                    let mut changed = false;
                    for result in results {
                        let (root, summary) = match result {
                            Ok(read) => read,
                            Err(err) => {
                                changed |= report_problem(ws, Some(&err.to_string()));
                                continue;
                            }
                        };
                        if ws.git_summary_for_root(&root) == Some(&summary) {
                            continue;
                        }
                        changed = true;
                        let valid: HashSet<GitChangeKey> =
                            ordered_git_keys(&summary).into_iter().collect();
                        if let Some(selected) = ws.git_selected_mut_for_root(&root) {
                            selected.retain(|key| valid.contains(key));
                        }
                        ws.set_git_summary_for_root(&root, summary);
                    }
                    if changed {
                        merge_conflicts::sync_listed(ws, window, cx);
                        ws.bump_chat_changed_files_stats(window, cx);
                        cx.notify();
                    }
                } else {
                    ws.request_git_refresh(GitRefreshScope::Status(roots), window, cx);
                }
                ws.finish_git_queue_step(queue_gen, window, cx);
            });
        })
        .detach();
    }

    /// Fetches remotes in the background without holding the operation slot, so stage and
    /// unstage never wait for a slow remote; a full refresh follows once the fetch ends.
    pub(crate) fn refresh_git_with_remote_async(
        &mut self,
        scope: GitRemoteFetchScope,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        if !self.git.queue.try_start_remote_fetch() {
            return;
        }
        let queue_gen = self.git.queue.generation();

        let root = repo.root().to_path_buf();
        let root_has_upstream = self
            .git
            .summary
            .as_ref()
            .is_some_and(|summary| summary.upstream.is_some());
        let submodules: Vec<(String, GitRepo)> = self
            .git
            .submodules
            .iter()
            .filter(|sub| sub.summary.upstream.is_some())
            .map(|sub| (sub.rel_path.clone(), sub.repo.clone()))
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            let fetch = cx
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
                    for (rel_path, sub_repo) in &submodules {
                        fetch_submodule_remote(rel_path, sub_repo);
                    }
                    fetch
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if let Err(err) = &fetch
                    && ws.git.repo.as_ref().is_some_and(|repo| repo.root() == root)
                {
                    log_automatic_fetch_failure(err);
                }
                ws.finish_git_remote_fetch(queue_gen, window, cx);
            });
        })
        .detach();
    }
}
