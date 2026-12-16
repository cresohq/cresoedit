//! Change-gated background Git status and remote fetch refresh routines.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use creso_git::{BranchInfo, CommitNode, GitIdentity, RepoSummary, StashEntry};
use gpui_kit::{Context, Window};

use super::{
    GIT_BACKGROUND_FETCH_TIMEOUT, GIT_BACKGROUND_FULL_FETCH_TIMEOUT, GitRemoteFetchScope,
    log_automatic_fetch_failure,
};
use crate::git_panel::GitChangeKey;
use crate::git_panel::submodules::SubmoduleRefreshSnapshot;
use crate::workspace::CresoWorkspace;
use crate::workspace::git_selection::ordered_git_keys;
use crate::workspace::git_submodules::collect_submodule_snapshots;

impl CresoWorkspace {
    pub(crate) fn refresh_git_with_remote_async(
        &mut self,
        scope: GitRemoteFetchScope,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        if !self.git.queue.try_start_background() {
            return;
        }
        let queue_gen = self.git.queue.generation();

        let root = repo.root().to_path_buf();
        let root_has_upstream = self
            .git
            .summary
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
                if ws.git.repo.as_ref().is_some_and(|repo| repo.root() == root) {
                    if let Err(err) = &result.0 {
                        log_automatic_fetch_failure(err);
                    }
                    ws.apply_git_refresh_result(
                        result.1.ok(),
                        result.2,
                        result.3,
                        result.4,
                        result.5,
                        result.6,
                        window,
                        cx,
                    );
                }
                ws.finish_git_queue_step(queue_gen, window, cx);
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
        if !self.git.queue.try_start_background() {
            return;
        }
        let queue_gen = self.git.queue.generation();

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
                    if ws.is_root_git_repo(&repo_root) {
                        if ws.git.branches != result.2 {
                            ws.git.branches = result.2;
                            changed = true;
                        }
                    } else if let Some(sub) = ws
                        .git
                        .submodules
                        .iter_mut()
                        .find(|sub| sub.repo.root() == repo_root)
                        && sub.branches != result.2
                    {
                        sub.branches = result.2;
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                }
                ws.finish_git_queue_step(queue_gen, window, cx);
            });
        })
        .detach();
    }

    pub(crate) fn refresh_git_async(&mut self, window: &Window, cx: &Context<'_, Self>) {
        if self.git.repo.is_none() {
            return;
        }
        if !self.git.queue.request_refresh() {
            return;
        }
        self.spawn_git_status_refresh(window, cx);
    }

    pub(super) fn spawn_git_status_refresh(&self, window: &Window, cx: &Context<'_, Self>) {
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        let queue_gen = self.git.queue.generation();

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
                if ws.git.repo.as_ref().is_some_and(|repo| repo.root() == root) {
                    ws.apply_git_refresh_result(
                        result.0.ok(),
                        result.1,
                        result.2,
                        result.3,
                        result.4,
                        result.5,
                        window,
                        cx,
                    );
                }
                ws.finish_git_queue_step(queue_gen, window, cx);
            });
        })
        .detach();
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Coalesced Git refresh result fields applied in one change-gated workspace update"
    )]
    fn apply_git_refresh_result(
        &mut self,
        summary: Option<RepoSummary>,
        branches: Vec<BranchInfo>,
        identity: Option<GitIdentity>,
        history: Vec<CommitNode>,
        stashes: Vec<StashEntry>,
        submodules: Vec<SubmoduleRefreshSnapshot>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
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
        if summary_changed || meta_changed || sub_changed {
            cx.notify();
        }
    }
}
