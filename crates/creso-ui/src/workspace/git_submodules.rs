//! Workspace helpers for multi-repository Git (root repository + initialized submodules).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_core::{GitProfile, ROOT_REPO_KEY, WorkspaceGitPanelState};
use creso_git::{BranchInfo, GitErrorCode, GitRepo, RepoSummary};
use gpui_kit::component::input::TextareaState;
use gpui_kit::{Context, Entity, Window};
use tracing::{debug, warn};

use super::CresoWorkspace;
use super::git_selection::ordered_git_keys;
use crate::git_panel::submodules::{
    GitRepoView, SubmoduleGitState, SubmoduleRefreshSnapshot, collect_submodule_paths_from_summary,
    pick_repo_root_for_file, submodule_has_panel_activity, total_workspace_git_changes,
};
use crate::git_panel::{
    GitChangeKey, GitOperationStatus, GitPanelCollapseState, GitPanelSection, PendingDiscard,
    SidebarTab,
};

/// Discovers initialized submodules under `root_repo` on a background thread and collects their
/// status, branches, identity, history, and stashes (optionally fetching tracked remotes).
pub(super) fn collect_submodule_snapshots(
    root_repo: &GitRepo,
    root_summary: Option<&RepoSummary>,
    fetch_remotes: bool,
    profiles: &[GitProfile],
    bindings: &BTreeMap<String, String>,
) -> Vec<SubmoduleRefreshSnapshot> {
    let extra_paths = root_summary.map_or_default(collect_submodule_paths_from_summary);
    let discovered = root_repo.discover_submodules(&extra_paths);

    let mut snapshots = Vec::with_capacity(discovered.len());
    for (info, sub_repo) in discovered {
        if !profiles.is_empty() {
            let root_key = sub_repo.root().to_string_lossy().to_string();
            if let Some(profile) = bindings
                .get(&root_key)
                .and_then(|id| profiles.iter().find(|p| p.id == *id))
            {
                let _ = sub_repo.set_local_identity(&profile.name, &profile.email);
            }
        }

        let initial_status = sub_repo.status();
        let summary = if fetch_remotes
            && initial_status
                .as_ref()
                .is_ok_and(|summary| summary.upstream.is_some())
        {
            if let Err(err) = sub_repo.fetch_background(Duration::from_secs(15)) {
                if err.code() == GitErrorCode::CaseInsensitiveRefConflict {
                    debug!(
                        submodule = %info.rel_path,
                        ?err,
                        "Automatic submodule git fetch hit case-conflicting remote refs"
                    );
                } else {
                    warn!(
                        submodule = %info.rel_path,
                        ?err,
                        "Automatic submodule git fetch failed"
                    );
                }
            }
            sub_repo.status()
        } else {
            initial_status
        };

        let Ok(summary) = summary else {
            continue;
        };
        let branches = sub_repo.branches().unwrap_or_default();
        let identity = sub_repo.identity().ok();
        let history = sub_repo.log_graph(80).unwrap_or_default();
        let stashes = sub_repo.stash_list().unwrap_or_default();

        snapshots.push(SubmoduleRefreshSnapshot {
            rel_path: info.rel_path,
            repo: sub_repo,
            summary,
            branches,
            identity,
            history,
            stashes,
        });
    }

    snapshots
}

impl CresoWorkspace {
    /// Returns the canonical root of the workspace's primary Git repository, if any.
    pub(crate) fn root_git_repo_root(&self) -> Option<PathBuf> {
        self.git.repo.as_ref().map(|repo| repo.root().to_path_buf())
    }

    /// Returns `true` if `root` matches the primary workspace repository.
    pub(crate) fn is_root_git_repo(&self, root: &Path) -> bool {
        self.git
            .repo
            .as_ref()
            .is_some_and(|repo| repo.root() == root)
    }

    /// Returns `true` if `root` matches either the primary repository or any discovered submodule.
    pub(crate) fn has_git_repo(&self, root: &Path) -> bool {
        self.is_root_git_repo(root)
            || self
                .git
                .submodules
                .iter()
                .any(|sub| sub.repo.root() == root)
    }

    /// Resolves a cloned [`GitRepo`] handle for either the primary repo or a submodule by root.
    pub(crate) fn git_repo_for_root(&self, root: &Path) -> Option<GitRepo> {
        if self.is_root_git_repo(root) {
            return self.git.repo.clone();
        }
        self.git
            .submodules
            .iter()
            .find(|sub| sub.repo.root() == root)
            .map(|sub| sub.repo.clone())
    }

    /// Resolves the deepest Git repository (submodule before parent) that owns `file_path`.
    pub(crate) fn git_repo_for_file_path(&self, file_path: &Path) -> Option<GitRepo> {
        let canonical = self
            .explorer
            .canonical_paths
            .canonicalize(file_path)
            .unwrap_or_else(|| file_path.to_path_buf());
        let root_path = self.git.repo.as_ref().map(GitRepo::root);
        let picked = pick_repo_root_for_file(
            &canonical,
            root_path,
            self.git.submodules.iter().map(|sub| sub.repo.root()),
        )?;
        self.git_repo_for_root(picked)
    }

    /// Returns the status summary for the repository rooted at `root`.
    pub(crate) fn git_summary_for_root(&self, root: &Path) -> Option<&RepoSummary> {
        if self.is_root_git_repo(root) {
            return self.git.summary.as_deref();
        }
        self.git
            .submodules
            .iter()
            .find(|sub| sub.repo.root() == root)
            .map(|sub| &sub.summary)
    }

    /// Mutable status summary for the repository rooted at `root` (optimistic UI updates).
    pub(crate) fn git_summary_mut_for_root(&mut self, root: &Path) -> Option<&mut RepoSummary> {
        if self.is_root_git_repo(root) {
            // Copy-on-write: only clones while a remote snapshot still shares the summary.
            return self.git.summary.as_mut().map(std::sync::Arc::make_mut);
        }
        self.git
            .submodules
            .iter_mut()
            .find(|sub| sub.repo.root() == root)
            .map(|sub| &mut sub.summary)
    }

    /// Replaces the status summary for the repository rooted at `root`.
    pub(crate) fn set_git_summary_for_root(&mut self, root: &Path, summary: RepoSummary) {
        if self.is_root_git_repo(root) {
            self.git.summary = Some(std::sync::Arc::new(summary));
        } else if let Some(sub) = self
            .git
            .submodules
            .iter_mut()
            .find(|sub| sub.repo.root() == root)
        {
            sub.summary = summary;
        }
    }

    /// Returns the branch list for the repository rooted at `root`.
    pub(crate) fn git_branches_for_root(&self, root: &Path) -> &[BranchInfo] {
        if self.is_root_git_repo(root) {
            return &self.git.branches;
        }
        self.git
            .submodules
            .iter()
            .find(|sub| sub.repo.root() == root)
            .map_or(&[], |sub| sub.branches.as_slice())
    }

    /// Returns the commit message [`TextareaState`] entity for the repository rooted at `root`.
    pub(crate) fn git_commit_input_for_root(&self, root: &Path) -> Option<&Entity<TextareaState>> {
        if self.is_root_git_repo(root) {
            return Some(&self.git.commit_input);
        }
        self.git
            .submodules
            .iter()
            .find(|sub| sub.repo.root() == root)
            .map(|sub| &sub.commit_input)
    }

    /// Returns the operation status for the repository rooted at `root`.
    pub(crate) fn git_operation_status_for_root(&self, root: &Path) -> Option<&GitOperationStatus> {
        if self.is_root_git_repo(root) {
            return self.git.operation_status.as_ref();
        }
        self.git
            .submodules
            .iter()
            .find(|sub| sub.repo.root() == root)
            .and_then(|sub| sub.operation_status.as_ref())
    }

    /// Updates the operation status for the repository rooted at `root`.
    pub(crate) fn set_git_operation_status_for_root(
        &mut self,
        root: &Path,
        status: Option<GitOperationStatus>,
    ) {
        if self.is_root_git_repo(root) {
            self.git.operation_status = status;
        } else if let Some(sub) = self
            .git
            .submodules
            .iter_mut()
            .find(|sub| sub.repo.root() == root)
        {
            sub.operation_status = status;
        }
    }

    /// Switches Changes vs History tab for the repository rooted at `root`.
    pub(crate) fn set_git_panel_section_for_root(&mut self, root: &Path, section: GitPanelSection) {
        if self.is_root_git_repo(root) {
            self.git.section = section;
        } else if let Some(sub) = self
            .git
            .submodules
            .iter_mut()
            .find(|sub| sub.repo.root() == root)
        {
            sub.section = section;
        }
    }

    /// Returns the workspace config key used in `AppConfig::git_panel_workspaces`.
    fn workspace_git_panel_key(&self) -> Option<String> {
        self.git
            .repo
            .as_ref()
            .map(|repo| repo.root().to_string_lossy().into_owned())
    }

    /// Returns the persisted per-workspace Git panel preferences for the active workspace, if any.
    fn saved_workspace_git_panel_state(&self) -> Option<&WorkspaceGitPanelState> {
        let key = self.workspace_git_panel_key()?;
        self.config.git_panel_workspaces.get(&key)
    }

    /// Returns the per-repo key (`""` for root, relative forward-slash path for a submodule).
    fn git_repo_state_key(&self, root: &Path) -> Option<String> {
        if self.is_root_git_repo(root) {
            return Some(ROOT_REPO_KEY.to_owned());
        }
        self.git
            .submodules
            .iter()
            .find(|sub| sub.repo.root() == root)
            .map(|sub| sub.rel_path.clone())
    }

    /// Restores the saved root collapse flags for the currently discovered workspace repository.
    pub(super) fn restore_root_git_panel_collapse(&mut self) {
        let Some(saved) = self.saved_workspace_git_panel_state().cloned() else {
            self.git.collapse = GitPanelCollapseState::default();
            return;
        };
        self.git.collapse = GitPanelCollapseState {
            root_collapsed: saved.is_repo_collapsed(ROOT_REPO_KEY),
            stashes_collapsed: saved.is_stashes_collapsed(ROOT_REPO_KEY),
            submodules_collapsed: saved.is_submodules_collapsed(ROOT_REPO_KEY),
        };
    }

    fn update_workspace_git_panel_state(
        &mut self,
        cx: &mut Context<'_, Self>,
        mutate: impl FnOnce(&mut WorkspaceGitPanelState),
    ) {
        let Some(ws_key) = self.workspace_git_panel_key() else {
            return;
        };
        let entry = self
            .config
            .git_panel_workspaces
            .entry(ws_key.clone())
            .or_default();
        mutate(entry);
        if entry.is_empty() {
            self.config.git_panel_workspaces.remove(&ws_key);
        }
        self.persist_config_async(cx);
    }

    /// Toggles collapsed state for a repository section in multi-repo Git view and persists it per
    /// workspace.
    pub(crate) fn toggle_git_repo_collapsed(&mut self, root: &Path, cx: &mut Context<'_, Self>) {
        let collapsed = if self.is_root_git_repo(root) {
            self.git.collapse.root_collapsed = !self.git.collapse.root_collapsed;
            Some(self.git.collapse.root_collapsed)
        } else if let Some(sub) = self
            .git
            .submodules
            .iter_mut()
            .find(|sub| sub.repo.root() == root)
        {
            sub.collapse.root_collapsed = !sub.collapse.root_collapsed;
            Some(sub.collapse.root_collapsed)
        } else {
            None
        };
        if let (Some(repo_key), Some(collapsed)) = (self.git_repo_state_key(root), collapsed) {
            self.update_workspace_git_panel_state(cx, |state| {
                state.set_repo_collapsed(&repo_key, collapsed);
            });
        }
    }

    /// Toggles the Stashes drawer collapse state for the repository rooted at `root` and persists
    /// it per workspace.
    pub(crate) fn toggle_git_stashes_collapsed(&mut self, root: &Path, cx: &mut Context<'_, Self>) {
        let collapsed = if self.is_root_git_repo(root) {
            self.git.collapse.stashes_collapsed = !self.git.collapse.stashes_collapsed;
            Some(self.git.collapse.stashes_collapsed)
        } else if let Some(sub) = self
            .git
            .submodules
            .iter_mut()
            .find(|sub| sub.repo.root() == root)
        {
            sub.collapse.stashes_collapsed = !sub.collapse.stashes_collapsed;
            Some(sub.collapse.stashes_collapsed)
        } else {
            None
        };
        if let (Some(repo_key), Some(collapsed)) = (self.git_repo_state_key(root), collapsed) {
            self.update_workspace_git_panel_state(cx, |state| {
                state.set_stashes_collapsed(&repo_key, collapsed);
            });
        }
    }

    /// Toggles the inline `SUBMODULES (n)` group collapse state for the repository rooted at
    /// `root` and persists it per workspace.
    pub(crate) fn toggle_git_submodules_collapsed(
        &mut self,
        root: &Path,
        cx: &mut Context<'_, Self>,
    ) {
        let collapsed = if self.is_root_git_repo(root) {
            self.git.collapse.submodules_collapsed = !self.git.collapse.submodules_collapsed;
            Some(self.git.collapse.submodules_collapsed)
        } else if let Some(sub) = self
            .git
            .submodules
            .iter_mut()
            .find(|sub| sub.repo.root() == root)
        {
            sub.collapse.submodules_collapsed = !sub.collapse.submodules_collapsed;
            Some(sub.collapse.submodules_collapsed)
        } else {
            None
        };
        if let (Some(repo_key), Some(collapsed)) = (self.git_repo_state_key(root), collapsed) {
            self.update_workspace_git_panel_state(cx, |state| {
                state.set_submodules_collapsed(&repo_key, collapsed);
            });
        }
    }

    /// Reorders repository sections in multi-repo view by dropping `source_key` onto `target_key`,
    /// persisting the new order for the active workspace.
    pub(crate) fn reorder_git_repo_section(
        &mut self,
        source_key: &str,
        target_key: &str,
        cx: &mut Context<'_, Self>,
    ) {
        let visible_keys: Vec<String> = self
            .visible_git_repo_views(cx)
            .into_iter()
            .map(|view| view.repo_key)
            .collect();
        let mut changed = false;
        self.update_workspace_git_panel_state(cx, |state| {
            changed = state.move_repo_to_target(&visible_keys, source_key, target_key);
        });
        if changed {
            cx.notify();
        }
    }

    /// Moves a repository section up (`delta = -1`) or down (`delta = 1`) in multi-repo view,
    /// persisting the new order for the active workspace.
    pub(crate) fn move_git_repo_section(
        &mut self,
        repo_key: &str,
        delta: isize,
        cx: &mut Context<'_, Self>,
    ) {
        let visible_keys: Vec<String> = self
            .visible_git_repo_views(cx)
            .into_iter()
            .map(|view| view.repo_key)
            .collect();
        let mut changed = false;
        self.update_workspace_git_panel_state(cx, |state| {
            changed = state.move_repo_by_delta(&visible_keys, repo_key, delta);
        });
        if changed {
            cx.notify();
        }
    }

    /// Returns the current Changes selection set for the repository rooted at `root`.
    pub(crate) fn git_selected_for_root(&self, root: &Path) -> Option<&HashSet<GitChangeKey>> {
        if self.is_root_git_repo(root) {
            return Some(&self.git.selected);
        }
        self.git
            .submodules
            .iter()
            .find(|sub| sub.repo.root() == root)
            .map(|sub| &sub.selected)
    }

    /// Returns mutable access to the Changes selection set for the repository rooted at `root`.
    pub(crate) fn git_selected_mut_for_root(
        &mut self,
        root: &Path,
    ) -> Option<&mut HashSet<GitChangeKey>> {
        if self.is_root_git_repo(root) {
            return Some(&mut self.git.selected);
        }
        self.git
            .submodules
            .iter_mut()
            .find(|sub| sub.repo.root() == root)
            .map(|sub| &mut sub.selected)
    }

    /// Returns the selection anchor for the repository rooted at `root`.
    pub(crate) fn git_selection_anchor_for_root(&self, root: &Path) -> Option<&GitChangeKey> {
        if self.is_root_git_repo(root) {
            return self.git.selection_anchor.as_ref();
        }
        self.git
            .submodules
            .iter()
            .find(|sub| sub.repo.root() == root)
            .and_then(|sub| sub.selection_anchor.as_ref())
    }

    /// Updates the selection anchor for the repository rooted at `root`.
    pub(crate) fn set_git_selection_anchor_for_root(
        &mut self,
        root: &Path,
        anchor: Option<GitChangeKey>,
    ) {
        if self.is_root_git_repo(root) {
            self.git.selection_anchor = anchor;
        } else if let Some(sub) = self
            .git
            .submodules
            .iter_mut()
            .find(|sub| sub.repo.root() == root)
        {
            sub.selection_anchor = anchor;
        }
    }

    /// Sets or clears the pending discard confirmation banner for the repository rooted at `root`.
    pub(crate) fn set_pending_discard_for_root(
        &mut self,
        root: &Path,
        pending: Option<PendingDiscard>,
    ) {
        if self.is_root_git_repo(root) {
            self.git.pending_discard = pending;
        } else if let Some(sub) = self
            .git
            .submodules
            .iter_mut()
            .find(|sub| sub.repo.root() == root)
        {
            sub.pending_discard = pending;
        }
    }

    /// Takes the pending discard confirmation for the repository rooted at `root`.
    pub(crate) fn take_pending_discard_for_root(&mut self, root: &Path) -> Option<PendingDiscard> {
        if self.is_root_git_repo(root) {
            return self.git.pending_discard.take();
        }
        self.git
            .submodules
            .iter_mut()
            .find(|sub| sub.repo.root() == root)
            .and_then(|sub| sub.pending_discard.take())
    }

    /// Returns `true` if either the primary repository or any submodule has a configured upstream.
    pub(crate) fn any_git_repo_has_upstream(&self) -> bool {
        self.git
            .summary
            .as_ref()
            .is_some_and(|summary| summary.upstream.is_some())
            || self
                .git
                .submodules
                .iter()
                .any(|sub| sub.summary.upstream.is_some())
    }

    /// Clears any transient `Queued("Waiting for Git…")` status across root and submodules so
    /// a queued indicator can never linger after its job starts or drains.
    pub(super) fn clear_queued_git_statuses(&mut self) {
        if self
            .git
            .operation_status
            .as_ref()
            .is_some_and(GitOperationStatus::is_queued)
        {
            self.git.operation_status = None;
        }
        for sub in &mut self.git.submodules {
            if sub
                .operation_status
                .as_ref()
                .is_some_and(GitOperationStatus::is_queued)
            {
                sub.operation_status = None;
            }
        }
    }

    /// Returns `true` if any repository (primary or submodule) currently has a running operation.
    pub(crate) fn any_git_operation_running(&self) -> bool {
        self.git
            .operation_status
            .as_ref()
            .is_some_and(GitOperationStatus::is_busy)
            || self.git.submodules.iter().any(|sub| {
                sub.operation_status
                    .as_ref()
                    .is_some_and(GitOperationStatus::is_busy)
            })
    }

    /// Total workspace change count across the root repository and discovered submodules.
    pub(crate) fn total_git_changes(&self) -> usize {
        let Some(root) = self.git.summary.as_ref() else {
            return 0;
        };
        let subs: Vec<(&str, &RepoSummary)> = self
            .git
            .submodules
            .iter()
            .map(|sub| (sub.rel_path.as_str(), &sub.summary))
            .collect();
        total_workspace_git_changes(root, &subs)
    }

    /// Reconciles refreshed submodule snapshots into `self.git.submodules`, preserving UI state
    /// (commit message drafts, collapse toggles, active sections, selections) across refreshes.
    ///
    /// Returns `(any_changed, head_changed)` so periodic Git polls can skip redundant UI notifies
    /// and editor gutter/blame reloads when nothing changed.
    pub(super) fn apply_submodule_snapshots(
        &mut self,
        snapshots: Vec<SubmoduleRefreshSnapshot>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> (bool, bool) {
        if snapshots.is_empty() && self.git.submodules.is_empty() {
            return (false, false);
        }
        let mut previous: HashMap<PathBuf, SubmoduleGitState> = self
            .git
            .submodules
            .drain(..)
            .map(|state| (state.repo.root().to_path_buf(), state))
            .collect();

        let saved = self.saved_workspace_git_panel_state().cloned();
        let mut next = Vec::with_capacity(snapshots.len());
        let mut any_changed = false;
        let mut head_changed = false;
        for snap in snapshots {
            let valid: HashSet<GitChangeKey> =
                ordered_git_keys(&snap.summary).into_iter().collect();
            if let Some(mut existing) = previous.remove(snap.repo.root()) {
                let prev_head = existing.history.first().map(|c| c.hash.as_str());
                let next_head = snap.history.first().map(|c| c.hash.as_str());
                if prev_head != next_head || existing.summary.branch != snap.summary.branch {
                    head_changed = true;
                }
                if existing.rel_path != snap.rel_path
                    || existing.summary != snap.summary
                    || existing.branches != snap.branches
                    || existing.identity != snap.identity
                    || existing.history != snap.history
                    || existing.stashes != snap.stashes
                {
                    any_changed = true;
                }
                existing.rel_path = snap.rel_path;
                existing.repo = snap.repo;
                existing.summary = snap.summary;
                existing.branches = snap.branches;
                existing.identity = snap.identity;
                existing.history = snap.history;
                existing.stashes = snap.stashes;
                existing.selected.retain(|key| valid.contains(key));
                if existing
                    .selection_anchor
                    .as_ref()
                    .is_some_and(|key| !valid.contains(key))
                {
                    existing.selection_anchor = None;
                }
                next.push(existing);
            } else {
                any_changed = true;
                head_changed = true;
                let commit_input = Self::create_git_commit_input(window, cx);
                let collapse =
                    saved
                        .as_ref()
                        .map_or_else(GitPanelCollapseState::default, |state| {
                            GitPanelCollapseState {
                                root_collapsed: state.is_repo_collapsed(&snap.rel_path),
                                stashes_collapsed: state.is_stashes_collapsed(&snap.rel_path),
                                submodules_collapsed: state.is_submodules_collapsed(&snap.rel_path),
                            }
                        });
                next.push(SubmoduleGitState {
                    rel_path: snap.rel_path,
                    repo: snap.repo,
                    summary: snap.summary,
                    branches: snap.branches,
                    identity: snap.identity,
                    history: snap.history,
                    stashes: snap.stashes,
                    section: GitPanelSection::Changes,
                    collapse,
                    commit_input,
                    operation_status: None,
                    selected: HashSet::new(),
                    selection_anchor: None,
                    pending_discard: None,
                });
            }
        }

        if !previous.is_empty() {
            any_changed = true;
            head_changed = true;
            for root in previous.keys() {
                self.git.commit_history_nav.remove(root);
            }
        }
        self.git.submodules = next;
        (any_changed, head_changed)
    }

    /// Builds borrowed [`GitRepoView`] slices for the root repository and every submodule that
    /// currently has Git activity, sorted by any custom per-workspace section order.
    pub(crate) fn visible_git_repo_views(&self, cx: &Context<'_, Self>) -> Vec<GitRepoView<'_>> {
        let (Some(root_repo), Some(root_summary)) = (&self.git.repo, &self.git.summary) else {
            return Vec::new();
        };

        let root_title = root_repo
            .root()
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or("Repository")
            .to_owned();

        let mut views = vec![GitRepoView {
            repo: root_repo,
            summary: root_summary,
            history: &self.git.history,
            stashes: &self.git.stashes,
            section: self.git.section,
            collapse: self.git.collapse,
            commit_input: &self.git.commit_input,
            operation_status: self.git.operation_status.as_ref(),
            selected: &self.git.selected,
            pending_discard: self.git.pending_discard.as_ref(),
            repo_key: ROOT_REPO_KEY.to_owned(),
            title: root_title,
            is_submodule: false,
            ui_slot: 0,
        }];

        for (idx, sub) in self.git.submodules.iter().enumerate() {
            let op_active_or_err = sub
                .operation_status
                .as_ref()
                .is_some_and(GitOperationStatus::is_active_or_error);
            let has_draft = !sub.commit_input.read(cx).value().trim().is_empty();
            if !submodule_has_panel_activity(
                &sub.summary,
                !sub.stashes.is_empty(),
                op_active_or_err,
                has_draft,
            ) {
                continue;
            }

            views.push(GitRepoView {
                repo: &sub.repo,
                summary: &sub.summary,
                history: &sub.history,
                stashes: &sub.stashes,
                section: sub.section,
                collapse: sub.collapse,
                commit_input: &sub.commit_input,
                operation_status: sub.operation_status.as_ref(),
                selected: &sub.selected,
                pending_discard: sub.pending_discard.as_ref(),
                repo_key: sub.rel_path.clone(),
                title: sub.rel_path.clone(),
                is_submodule: true,
                ui_slot: idx.saturating_add(1),
            });
        }

        if let Some(saved) = self.saved_workspace_git_panel_state() {
            saved.sort_by_order(&mut views, |view| view.repo_key.as_str());
        }

        views
    }

    /// Switches the sidebar to Files and reveals, expands, and selects `dir_path` in the Explorer.
    pub(crate) fn reveal_folder_in_explorer(
        &mut self,
        dir_path: &Path,
        cx: &mut Context<'_, Self>,
    ) {
        self.config.sidebar_visible = true;
        self.sidebar_tab = SidebarTab::Files;

        let Some(resolved) = self.resolve_sidebar_path(dir_path) else {
            cx.notify();
            return;
        };

        if let Some(index) = &self.explorer.tree {
            let root = index.root_path.clone();
            let mut cursor = Some(resolved.as_path());
            while let Some(dir) = cursor {
                if dir == root || !dir.starts_with(&root) {
                    break;
                }
                self.explorer.expanded_dirs.insert(dir.to_path_buf());
                cursor = dir.parent();
            }
        }

        self.modal.explorer_prompt = None;
        self.explorer.selected_tree_paths.clear();
        self.explorer.selected_tree_paths.insert(resolved.clone());
        self.explorer.selection_anchor = Some(resolved.clone());
        self.explorer.focused_tree_path = Some(resolved.clone());

        self.reveal_explorer_path(resolved, cx);
        cx.notify();
    }
}
