//! Workspace helpers for multi-repository Git (root repository + initialized submodules).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_core::{ROOT_REPO_KEY, WorkspaceGitPanelState};
use creso_git::{BranchInfo, GitRepo, RepoSummary};
use creso_kit::component::input::TextareaState;
use creso_kit::{App, Context, Entity, Window};

use super::CresoWorkspace;
use super::git_selection::ordered_git_keys;
use super::state::GitWorkspaceState;
use crate::git_panel::submodules::{
    SubmoduleGitState, SubmoduleRefreshSnapshot, pick_repo_root_for_file,
    total_workspace_git_changes,
};
use crate::git_panel::{
    GitChangeKey, GitOperationStatus, GitPanelCollapseState, GitPanelSection, PendingDiscard,
    SidebarTab, git_panel_model,
};

mod collect;
pub(super) use collect::collect_submodule_snapshots;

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

    /// The discovered submodule rooted at `root`.
    pub(crate) fn submodule_for_root(&self, root: &Path) -> Option<&SubmoduleGitState> {
        self.git
            .submodules
            .iter()
            .find(|sub| sub.repo.root() == root)
    }

    /// The part of the state of the repository rooted at `root`, read with `primary` from the
    /// workspace's own repository or with `submodule` from a submodule.
    pub(super) fn git_state_for_root<'a, T>(
        &'a self,
        root: &Path,
        primary: impl FnOnce(&'a GitWorkspaceState) -> T,
        submodule: impl FnOnce(&'a SubmoduleGitState) -> T,
    ) -> Option<T> {
        if self.is_root_git_repo(root) {
            return Some(primary(&self.git));
        }
        self.submodule_for_root(root).map(submodule)
    }

    /// Mutable counterpart of [`Self::git_state_for_root`].
    pub(super) fn git_state_mut_for_root<'a, T>(
        &'a mut self,
        root: &Path,
        primary: impl FnOnce(&'a mut GitWorkspaceState) -> T,
        submodule: impl FnOnce(&'a mut SubmoduleGitState) -> T,
    ) -> Option<T> {
        if self.is_root_git_repo(root) {
            return Some(primary(&mut self.git));
        }
        self.git
            .submodules
            .iter_mut()
            .find(|sub| sub.repo.root() == root)
            .map(submodule)
    }

    /// Returns `true` if `root` matches either the primary repository or any discovered submodule.
    pub(crate) fn has_git_repo(&self, root: &Path) -> bool {
        self.is_root_git_repo(root) || self.submodule_for_root(root).is_some()
    }

    /// Resolves a cloned [`GitRepo`] handle for either the primary repo or a submodule by root.
    pub(crate) fn git_repo_for_root(&self, root: &Path) -> Option<GitRepo> {
        self.git_state_for_root(root, |git| git.repo.clone(), |sub| Some(sub.repo.clone()))?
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
        self.git_state_for_root(
            root,
            |git| git.summary.as_deref(),
            |sub| Some(&*sub.summary),
        )?
    }

    /// Mutable status summary for the repository rooted at `root` (optimistic UI updates).
    pub(crate) fn git_summary_mut_for_root(&mut self, root: &Path) -> Option<&mut RepoSummary> {
        // Copy-on-write: only clones while a remote snapshot still shares the summary.
        self.git_state_mut_for_root(
            root,
            |git| git.summary.as_mut().map(Arc::make_mut),
            |sub| Some(Arc::make_mut(&mut sub.summary)),
        )?
    }

    /// Replaces the status summary for the repository rooted at `root`.
    pub(crate) fn set_git_summary_for_root(&mut self, root: &Path, summary: RepoSummary) {
        let summary = Arc::new(summary);
        if self.is_root_git_repo(root) {
            self.git.summary = Some(summary);
        } else {
            self.git_state_mut_for_root(root, |_| (), |sub| sub.summary = summary);
        }
    }

    /// Returns the branch list for the repository rooted at `root`.
    pub(crate) fn git_branches_for_root(&self, root: &Path) -> &[BranchInfo] {
        self.git_state_for_root(
            root,
            |git| git.branches.as_slice(),
            |sub| sub.branches.as_slice(),
        )
        .unwrap_or_default()
    }

    /// Returns the commit message [`TextareaState`] entity for the repository rooted at `root`.
    pub(crate) fn git_commit_input_for_root(&self, root: &Path) -> Option<&Entity<TextareaState>> {
        self.git_state_for_root(root, |git| &git.commit_input, |sub| &sub.commit_input)
    }

    /// Returns the operation status for the repository rooted at `root`.
    pub(crate) fn git_operation_status_for_root(&self, root: &Path) -> Option<&GitOperationStatus> {
        self.git_state_for_root(
            root,
            |git| git.operation_status.as_ref(),
            |sub| sub.operation_status.as_ref(),
        )?
    }

    /// Updates the operation status for the repository rooted at `root`.
    pub(crate) fn set_git_operation_status_for_root(
        &mut self,
        root: &Path,
        status: Option<GitOperationStatus>,
    ) {
        if let Some(slot) = self.git_state_mut_for_root(
            root,
            |git| &mut git.operation_status,
            |sub| &mut sub.operation_status,
        ) {
            *slot = status;
        }
    }

    /// Switches Changes vs History tab for the repository rooted at `root`.
    pub(crate) fn set_git_panel_section_for_root(&mut self, root: &Path, section: GitPanelSection) {
        if let Some(slot) =
            self.git_state_mut_for_root(root, |git| &mut git.section, |sub| &mut sub.section)
        {
            *slot = section;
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
    pub(crate) fn saved_workspace_git_panel_state(&self) -> Option<&WorkspaceGitPanelState> {
        let key = self.workspace_git_panel_key()?;
        self.config.git_panel_workspaces.get(&key)
    }

    /// Returns the per-repo key (`""` for root, relative forward-slash path for a submodule).
    fn git_repo_state_key(&self, root: &Path) -> Option<String> {
        self.git_state_for_root(
            root,
            |_| ROOT_REPO_KEY.to_owned(),
            |sub| sub.rel_path.clone(),
        )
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

    /// Flips the collapse flag `flag` of the repository rooted at `root` and persists it per
    /// workspace with `save`.
    fn toggle_git_collapse(
        &mut self,
        root: &Path,
        flag: impl FnOnce(&mut GitPanelCollapseState) -> &mut bool,
        save: impl FnOnce(&mut WorkspaceGitPanelState, &str, bool),
        cx: &mut Context<'_, Self>,
    ) {
        let Some(repo_key) = self.git_repo_state_key(root) else {
            return;
        };
        let Some(collapse) =
            self.git_state_mut_for_root(root, |git| &mut git.collapse, |sub| &mut sub.collapse)
        else {
            return;
        };
        let flag = flag(collapse);
        *flag = !*flag;
        let collapsed = *flag;
        self.update_workspace_git_panel_state(cx, |state| save(state, &repo_key, collapsed));
    }

    /// Toggles collapsed state for a repository section in multi-repo Git view and persists it per
    /// workspace.
    pub(crate) fn toggle_git_repo_collapsed(&mut self, root: &Path, cx: &mut Context<'_, Self>) {
        self.toggle_git_collapse(
            root,
            |collapse| &mut collapse.root_collapsed,
            WorkspaceGitPanelState::set_repo_collapsed,
            cx,
        );
    }

    /// Toggles the Stashes drawer collapse state for the repository rooted at `root` and persists
    /// it per workspace.
    pub(crate) fn toggle_git_stashes_collapsed(&mut self, root: &Path, cx: &mut Context<'_, Self>) {
        self.toggle_git_collapse(
            root,
            |collapse| &mut collapse.stashes_collapsed,
            WorkspaceGitPanelState::set_stashes_collapsed,
            cx,
        );
    }

    /// Toggles the inline `SUBMODULES (n)` group collapse state for the repository rooted at
    /// `root` and persists it per workspace.
    pub(crate) fn toggle_git_submodules_collapsed(
        &mut self,
        root: &Path,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_git_collapse(
            root,
            |collapse| &mut collapse.submodules_collapsed,
            WorkspaceGitPanelState::set_submodules_collapsed,
            cx,
        );
    }

    /// Reorders repository sections in multi-repo view by dropping `source_key` onto `target_key`,
    /// persisting the new order for the active workspace.
    pub(crate) fn reorder_git_repo_section(
        &mut self,
        source_key: &str,
        target_key: &str,
        cx: &mut Context<'_, Self>,
    ) {
        let visible_keys = self.visible_git_repo_keys(cx);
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
        let visible_keys = self.visible_git_repo_keys(cx);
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
        self.git_state_for_root(root, |git| &git.selected, |sub| &sub.selected)
    }

    /// Returns mutable access to the Changes selection set for the repository rooted at `root`.
    pub(crate) fn git_selected_mut_for_root(
        &mut self,
        root: &Path,
    ) -> Option<&mut HashSet<GitChangeKey>> {
        self.git_state_mut_for_root(root, |git| &mut git.selected, |sub| &mut sub.selected)
    }

    /// Returns the selection anchor for the repository rooted at `root`.
    pub(crate) fn git_selection_anchor_for_root(&self, root: &Path) -> Option<&GitChangeKey> {
        self.git_state_for_root(
            root,
            |git| git.selection_anchor.as_ref(),
            |sub| sub.selection_anchor.as_ref(),
        )?
    }

    /// Updates the selection anchor for the repository rooted at `root`.
    pub(crate) fn set_git_selection_anchor_for_root(
        &mut self,
        root: &Path,
        anchor: Option<GitChangeKey>,
    ) {
        if let Some(slot) = self.git_state_mut_for_root(
            root,
            |git| &mut git.selection_anchor,
            |sub| &mut sub.selection_anchor,
        ) {
            *slot = anchor;
        }
    }

    /// Sets or clears the pending discard confirmation banner for the repository rooted at `root`.
    pub(crate) fn set_pending_discard_for_root(
        &mut self,
        root: &Path,
        pending: Option<PendingDiscard>,
    ) {
        if let Some(slot) = self.git_state_mut_for_root(
            root,
            |git| &mut git.pending_discard,
            |sub| &mut sub.pending_discard,
        ) {
            *slot = pending;
        }
    }

    /// Takes the pending discard confirmation for the repository rooted at `root`.
    pub(crate) fn take_pending_discard_for_root(&mut self, root: &Path) -> Option<PendingDiscard> {
        self.git_state_mut_for_root(
            root,
            |git| git.pending_discard.take(),
            |sub| sub.pending_discard.take(),
        )?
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
            .map(|sub| (sub.rel_path.as_str(), &*sub.summary))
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
                let summary_changed = *existing.summary != snap.summary;
                let history_changed = *existing.history != snap.history;
                let stashes_changed = *existing.stashes != snap.stashes;
                if existing.rel_path != snap.rel_path
                    || summary_changed
                    || existing.branches != snap.branches
                    || existing.identity != snap.identity
                    || history_changed
                    || stashes_changed
                {
                    any_changed = true;
                }
                existing.rel_path = snap.rel_path;
                existing.repo = snap.repo;
                existing.branches = snap.branches;
                existing.identity = snap.identity;
                // Replaced only on change: the Git panel redraws when these pointers change.
                if summary_changed {
                    existing.summary = Arc::new(snap.summary);
                }
                if history_changed {
                    existing.history = Arc::new(snap.history);
                }
                if stashes_changed {
                    existing.stashes = Arc::new(snap.stashes);
                }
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
                    summary: Arc::new(snap.summary),
                    branches: snap.branches,
                    identity: snap.identity,
                    history: Arc::new(snap.history),
                    stashes: Arc::new(snap.stashes),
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

    /// Keys of the repository sections the Git sidebar shows, in their saved order.
    fn visible_git_repo_keys(&self, cx: &App) -> Vec<String> {
        git_panel_model(self)
            .shown_repos(cx)
            .into_iter()
            .map(|repo| repo.repo_key.clone())
            .collect()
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
