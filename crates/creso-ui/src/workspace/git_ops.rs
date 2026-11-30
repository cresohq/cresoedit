//! Git mutations: stage/commit/merge/rebase/stash and status refresh.

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

use creso_git::{GitRepo, StashEntry};
use gpui_kit::{Context, Window};
use tracing::warn;

use super::CresoWorkspace;
use super::git_selection::ordered_git_keys;
use super::git_worktree::WorktreeReport;
use crate::git_panel::SidebarTab;
use crate::git_panel::{GitChangeKey, GitOperationStatus, GitRemoteOperation};

const GIT_AUTO_REFRESH_TICK: Duration = Duration::from_secs(2);
const GIT_STATUS_REFRESH_FOCUSED: Duration = Duration::from_secs(2);
const GIT_STATUS_REFRESH_VISIBLE: Duration = Duration::from_secs(8);
const GIT_FETCH_REFRESH_FOCUSED: Duration = Duration::from_secs(20);
const GIT_FETCH_REFRESH_VISIBLE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GitAutoRefreshPolicy {
    status_interval: Duration,
    fetch_interval: Option<Duration>,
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
    pub(super) fn schedule_git_auto_refresh(window: &Window, cx: &Context<'_, Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let now = Instant::now();
            let mut last_status_refresh =
                now.checked_sub(GIT_STATUS_REFRESH_VISIBLE).unwrap_or(now);
            let mut last_fetch_refresh = now.checked_sub(GIT_FETCH_REFRESH_VISIBLE).unwrap_or(now);
            let mut was_focused = false;

            loop {
                cx.background_executor().timer(GIT_AUTO_REFRESH_TICK).await;
                let state = this.update_in(cx, |ws, window, cx| {
                    let git_visible =
                        ws.config.sidebar_visible && ws.sidebar_tab == SidebarTab::Git;
                    let git_focused = git_visible && ws.sidebar_focus_handle.is_focused(window);
                    let has_upstream = ws
                        .git_summary
                        .as_ref()
                        .is_some_and(|summary| summary.upstream.is_some());
                    let policy = git_auto_refresh_policy(git_visible, git_focused, has_upstream);
                    let busy = ws.git_repo_is_busy(cx)
                        || matches!(
                            ws.git_operation_status,
                            Some(GitOperationStatus::Running(_))
                        );

                    if busy {
                        return (git_focused, false, false);
                    }

                    let Some(policy) = policy else {
                        return (git_focused, false, false);
                    };

                    let focus_refresh = git_focused && !was_focused;
                    let should_fetch = focus_refresh
                        || policy
                            .fetch_interval
                            .is_some_and(|interval| last_fetch_refresh.elapsed() >= interval);
                    let should_refresh = should_fetch
                        || focus_refresh
                        || last_status_refresh.elapsed() >= policy.status_interval;

                    if should_fetch {
                        ws.refresh_git_with_remote_async(window, cx);
                    } else if should_refresh {
                        ws.refresh_git_async(window, cx);
                    }

                    (git_focused, should_refresh, should_fetch)
                });

                let Ok((is_focused, refreshed, fetched)) = state else {
                    break;
                };
                was_focused = is_focused;
                if refreshed {
                    last_status_refresh = Instant::now();
                }
                if fetched {
                    last_fetch_refresh = Instant::now();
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
        self.git_repo = None;
        self.git_summary = None;
        self.git_branches.clear();
        self.git_operation_status = None;
        self.git_identity = None;
        self.git_history.clear();
        self.git_stashes.clear();

        let probe_path = root_path.to_path_buf();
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
                    Some((repo, summary, branches, identity, history, stashes))
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if let Some((repo, summary, branches, identity, history, stashes)) = discovered {
                    ws.git_repo = Some(repo);
                    ws.git_summary = summary;
                    ws.git_branches = branches;
                    ws.git_identity = identity;
                    ws.git_history = history;
                    ws.git_stashes = stashes;
                    ws.refresh_all_editor_gutters(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn refresh_git_with_remote_async(&self, window: &Window, cx: &Context<'_, Self>) {
        let Some(repo) = self.git_repo.clone() else {
            return;
        };

        let root = repo.root().to_path_buf();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let fetch = repo.fetch();
                    let summary = repo.status();
                    let branches = repo.branches().unwrap_or_default();
                    let identity = repo.identity().ok();
                    let history = repo.log_graph(80).unwrap_or_default();
                    let stashes = repo.stash_list().unwrap_or_default();
                    (fetch, summary, branches, identity, history, stashes)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.git_repo.as_ref().is_none_or(|repo| repo.root() != root) {
                    return;
                }
                if let Err(err) = &result.0 {
                    warn!(?err, "Automatic git fetch failed");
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
                ws.refresh_all_editor_gutters(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn refresh_git_async(&self, window: &Window, cx: &Context<'_, Self>) {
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
                    (summary, branches, identity, history, stashes)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.git_repo.as_ref().is_none_or(|repo| repo.root() != root) {
                    return;
                }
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
                ws.refresh_all_editor_gutters(window, cx);
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn run_git_mutation<F>(
        &self,
        success_msg: String,
        clear_diff: bool,
        reload_tree: bool,
        op: F,
        window: &Window,
        cx: &Context<'_, Self>,
    ) where
        F: FnOnce(GitRepo) -> Result<(), creso_git::GitError> + Send + 'static,
    {
        let Some(repo) = self.git_repo.clone() else {
            return;
        };

        if self.git_repo_is_busy(cx) {
            return;
        }

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { op(repo) })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| match result {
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
                    cx.notify();
                }
                Err(err) => {
                    ws.set_error(crate::user_error::user_message(
                        crate::user_error::ErrorDomain::Git,
                        &err,
                    ));
                    ws.refresh_git_async(window, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(crate) fn git_stage_file_async(
        &self,
        rel_path: String,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let msg = format!("Staged: {rel_path}");
        self.run_git_mutation(
            msg,
            true,
            false,
            move |repo| repo.stage_file(&rel_path),
            window,
            cx,
        );
    }
    pub(crate) fn git_unstage_file_async(
        &self,
        rel_path: String,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let msg = format!("Unstaged: {rel_path}");
        self.run_git_mutation(
            msg,
            true,
            false,
            move |repo| repo.unstage_file(&rel_path),
            window,
            cx,
        );
    }
    pub(crate) fn git_stage_all_async(&self, window: &Window, cx: &Context<'_, Self>) {
        self.run_git_mutation(
            String::from("Staged all changes"),
            true,
            false,
            |repo| repo.stage_all(),
            window,
            cx,
        );
    }
    pub(crate) fn git_unstage_all_async(&self, window: &Window, cx: &Context<'_, Self>) {
        self.run_git_mutation(
            String::from("Unstaged all changes"),
            true,
            false,
            |repo| repo.unstage_all(),
            window,
            cx,
        );
    }
    pub(crate) fn confirm_git_discard(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        let Some(pending) = self.pending_discard.take() else {
            return;
        };
        let count = pending.items.len();
        let msg = pending.items.first().filter(|_| count == 1).map_or_else(
            || format!("Discarded {count} files"),
            |(path, _)| format!("Discarded: {path}"),
        );
        let paths: Vec<_> = pending.items.iter().map(|(path, _)| path.clone()).collect();
        self.git_selected.clear();
        self.run_git_discard_operation(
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
    pub(crate) fn git_commit_async(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        if self.git_repo_is_busy(cx)
            || matches!(
                self.git_operation_status,
                Some(GitOperationStatus::Running(_))
            )
        {
            return;
        }
        let Some(repo) = self.git_repo.clone() else {
            return;
        };
        let message = self.git_commit_input.read(cx).value().to_string();
        if message.trim().is_empty() {
            self.set_error("Enter a commit message first.");
            cx.notify();
            return;
        }

        self.git_operation_status = Some(GitOperationStatus::Running("Creating local commit…"));
        let root = repo.root().to_path_buf();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { repo.commit(&message) })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.git_repo.as_ref().is_none_or(|repo| repo.root() != root) {
                    return;
                }
                let notice = match result {
                    Ok(_) => {
                        ws.git_commit_input
                            .update(cx, |input, cx| input.set_value("", window, cx));
                        ws.active_diff = None;
                        ws.set_info("Commit created locally");
                        ws.refresh_git_async(window, cx);
                        Ok("Commit created locally".to_owned())
                    }
                    Err(err) => {
                        let error = format!("Commit failed: {err}");
                        ws.set_error(error.clone());
                        Err(error)
                    }
                };
                ws.git_operation_status = Some(GitOperationStatus::Finished(notice));
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn git_undo_last_commit_async(
        &mut self,
        allow_if_pushed: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.git_repo_is_busy(cx)
            || matches!(
                self.git_operation_status,
                Some(GitOperationStatus::Running(_))
            )
        {
            return;
        }
        let Some(repo) = self.git_repo.clone() else {
            return;
        };

        if !allow_if_pushed
            && self
                .git_summary
                .as_ref()
                .is_some_and(|s| s.upstream.is_some() && s.ahead == 0)
        {
            self.set_error(
                "Last commit is already pushed. Force undo is not enabled from the panel yet.",
            );
            cx.notify();
            return;
        }

        self.git_operation_status = Some(GitOperationStatus::Running("Undoing local commit…"));
        let root = repo.root().to_path_buf();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { repo.undo_last_commit(allow_if_pushed) })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.git_repo.as_ref().is_none_or(|repo| repo.root() != root) {
                    return;
                }
                let notice = match result {
                    Ok(message) => {
                        ws.git_commit_input
                            .update(cx, |input, cx| input.set_value(&message, window, cx));
                        ws.active_diff = None;
                        ws.set_info("Undid last commit (changes kept staged)");
                        ws.refresh_git_async(window, cx);
                        Ok("Undid last commit (changes kept staged)".to_owned())
                    }
                    Err(err) => {
                        let error = format!("Undo failed: {err}");
                        ws.set_error(error.clone());
                        Err(error)
                    }
                };
                ws.git_operation_status = Some(GitOperationStatus::Finished(notice));
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn run_git_remote_async(
        &mut self,
        operation: GitRemoteOperation,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if matches!(
            operation,
            GitRemoteOperation::Pull(_) | GitRemoteOperation::Sync
        ) {
            let branch = match operation {
                GitRemoteOperation::Sync => self
                    .git_summary
                    .as_ref()
                    .map(|summary| summary.branch.clone()),
                _ => None,
            };
            self.run_worktree_action(
                operation.progress(),
                WorktreeReport::Panel(operation.success().to_owned()),
                None,
                move |repo| {
                    branch.map_or_else(|| operation.run(&repo), |branch| repo.sync_branch(&branch))
                },
                window,
                cx,
            );
            return;
        }
        self.run_git_panel_operation(
            operation.progress(),
            operation.success().to_owned(),
            move |repo| operation.run(&repo),
            window,
            cx,
        );
    }
    pub(super) fn run_git_panel_operation(
        &mut self,
        progress: &'static str,
        success: String,
        operation: impl FnOnce(GitRepo) -> Result<(), creso_git::GitError> + Send + 'static,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(repo) = self.git_repo.clone() else {
            return;
        };
        if self.git_repo_is_busy(cx)
            || matches!(
                self.git_operation_status,
                Some(GitOperationStatus::Running(_))
            )
        {
            return;
        }
        self.git_operation_status = Some(GitOperationStatus::Running(progress));
        self.set_info(progress);
        cx.notify();

        let root = repo.root().to_path_buf();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { operation(repo) })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.git_repo.as_ref().is_none_or(|repo| repo.root() != root) {
                    return;
                }

                let notice = match result {
                    Ok(()) => {
                        ws.set_info(success.clone());
                        Ok(success)
                    }
                    Err(error) => {
                        let error = error.to_string();
                        ws.set_error(error.clone());
                        Err(error)
                    }
                };
                ws.git_operation_status = Some(GitOperationStatus::Finished(notice));

                ws.refresh_git_async(window, cx);
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn git_amend_async(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        let message = self.git_commit_input.read(cx).value().to_string();
        let message_opt = {
            let trimmed = message.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(message)
            }
        };
        if self
            .git_summary
            .as_ref()
            .is_some_and(|s| s.upstream.is_some() && s.ahead == 0)
        {
            self.set_error("Cannot amend: last commit is already pushed.");
            cx.notify();
            return;
        }
        let Some(repo) = self.git_repo.clone() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { repo.amend(message_opt.as_deref(), false) })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| match result {
                Ok(_) => {
                    ws.git_commit_input
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    ws.active_diff = None;
                    ws.set_info("Amended last commit");
                    ws.refresh_git_async(window, cx);
                    cx.notify();
                }
                Err(err) => {
                    ws.set_error(format!("Amend failed: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(crate) fn git_delete_branch_async(
        &self,
        branch: String,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let msg = format!("Deleted branch “{branch}”");
        self.run_git_mutation(
            msg,
            true,
            true,
            move |repo| repo.delete_branch(&branch, false),
            window,
            cx,
        );
    }
    pub(crate) fn git_delete_remote_branch_async(
        &self,
        remote_branch: String,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let msg = format!("Deleted remote branch “{remote_branch}”");
        self.run_git_mutation(
            msg,
            true,
            true,
            move |repo| repo.delete_remote_branch(&remote_branch),
            window,
            cx,
        );
    }
    pub(crate) fn git_merge_branch_async(
        &mut self,
        branch: String,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let msg = format!("Merged “{branch}”");
        self.run_git_file_operation(
            msg,
            move |repo| repo.merge_branch(&branch).map(|_| ()),
            window,
            cx,
        );
    }
    pub(crate) fn git_merge_into_branch_async(
        &mut self,
        source: String,
        destination: String,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let source_label = source
            .strip_prefix("refs/heads/")
            .or_else(|| source.strip_prefix("refs/remotes/"))
            .unwrap_or(&source);
        self.run_git_file_operation(
            format!("Merged “{source_label}” into “{destination}”"),
            move |repo| repo.merge_into_branch(&source, &destination).map(|_| ()),
            window,
            cx,
        );
    }
    pub(crate) fn git_rebase_onto_async(
        &mut self,
        onto: String,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let msg = format!("Rebased onto “{onto}”");
        self.run_git_file_operation(
            msg,
            move |repo| repo.rebase_onto(&onto).map(|_| ()),
            window,
            cx,
        );
    }
    pub(crate) fn git_abort_operation_async(
        &mut self,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let in_rebase = self.git_summary.as_ref().is_some_and(|s| s.in_rebase);
        if in_rebase {
            self.run_git_file_operation(
                String::from("Rebase aborted"),
                |repo| repo.abort_rebase(),
                window,
                cx,
            );
        } else {
            self.run_git_file_operation(
                String::from("Merge aborted"),
                |repo| repo.abort_merge(),
                window,
                cx,
            );
        }
    }
    pub(crate) fn git_continue_rebase_async(
        &mut self,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.run_git_file_operation(
            String::from("Rebase continued"),
            |repo| repo.continue_rebase().map(|_| ()),
            window,
            cx,
        );
    }
    pub(crate) fn git_stash_push_async(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        self.run_git_file_operation(
            String::from("Stashed changes"),
            |repo| repo.stash_push(None),
            window,
            cx,
        );
    }
    pub(crate) fn git_stash_pop_async(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        self.run_git_file_operation(
            String::from("Restored stash"),
            |repo| repo.stash_pop(),
            window,
            cx,
        );
    }
    pub(crate) fn git_stash_apply_async(
        &mut self,
        index: u32,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let msg = format!("Applied stash@{{{index}}}");
        self.run_git_file_operation(msg, move |repo| repo.stash_apply(index), window, cx);
    }
    pub(crate) fn confirm_git_stash_drop(
        &self,
        entry: StashEntry,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(repo) = &self.git_repo else { return };
        let root = repo.root().to_path_buf();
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
                if ws.git_repo.as_ref().is_some_and(|repo| repo.root() == root) {
                    ws.run_git_panel_operation(
                        "Dropping stash…",
                        format!("Dropped stash@{{{}}}", entry.index),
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
        GIT_FETCH_REFRESH_FOCUSED, GIT_FETCH_REFRESH_VISIBLE, GIT_STATUS_REFRESH_FOCUSED,
        GIT_STATUS_REFRESH_VISIBLE, git_auto_refresh_policy,
    };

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
