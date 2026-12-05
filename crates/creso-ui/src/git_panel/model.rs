//! Everything the Git sidebar draws, pushed by the workspace.
//!
//! [`super::view::GitPanelView`] renders only from this model, so a workspace notification that
//! changes none of it (typing in an editor, a status message, a save) leaves the Git panel alone.
//! Status, history and stashes are shared with the workspace and compared by pointer: the
//! workspace replaces them only when a refresh actually changed them, and optimistic updates go
//! through `Arc::make_mut`, which copies while this model holds the old value.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_core::{FileDisplay, GitSettings, ROOT_REPO_KEY};
use creso_git::{CommitNode, RepoSummary, StashEntry};
use gpui_kit::component::input::TextareaState;
use gpui_kit::{App, Entity, FocusHandle};

use super::submodules::submodule_has_panel_activity;
use super::{
    ActiveDiffView, AiCommitGenState, ChangeBucket, GitChangeKey, GitOperationStatus,
    GitPanelCollapseState, GitPanelSection, PendingDiscard,
};
use crate::file_icon_view::FileIcons;
use crate::workspace::CresoWorkspace;

/// The Git sidebar as last pushed by the workspace.
#[derive(Clone, PartialEq)]
pub(crate) struct GitPanelModel {
    /// The root repository first, then every discovered submodule, in the saved section order.
    /// Empty when the project has no repository.
    pub(crate) repos: Vec<GitRepoModel>,
    /// Discovered submodule paths in discovery order (the root's `SUBMODULES` group).
    pub(crate) submodule_paths: Vec<String>,
    /// A project folder is open (picks the empty-state message).
    pub(crate) has_project: bool,
    pub(crate) git_settings: GitSettings,
    pub(crate) file_display: FileDisplay,
    pub(crate) icons: FileIcons,
    /// A worktree session is active (conflict review is disabled).
    pub(crate) worktree_active: bool,
    pub(crate) ai_commit_gen: AiCommitGenState,
    pub(crate) ai_commit_gen_repo: Option<PathBuf>,
    pub(crate) active_diff: Option<ActiveDiffKey>,
    pub(crate) focus_handle: FocusHandle,
}

/// One repository section (the root repository or a submodule).
#[derive(Clone)]
pub(crate) struct GitRepoModel {
    /// Canonical repository root.
    pub(crate) root: PathBuf,
    pub(crate) summary: Arc<RepoSummary>,
    pub(crate) history: Arc<Vec<CommitNode>>,
    pub(crate) stashes: Arc<Vec<StashEntry>>,
    pub(crate) section: GitPanelSection,
    pub(crate) collapse: GitPanelCollapseState,
    pub(crate) commit_input: Entity<TextareaState>,
    pub(crate) operation_status: Option<GitOperationStatus>,
    pub(crate) selected: HashSet<GitChangeKey>,
    pub(crate) pending_discard: Option<PendingDiscard>,
    /// Stable key within the workspace (`""` for root repo, relative path for submodules).
    pub(crate) repo_key: String,
    pub(crate) title: String,
    pub(crate) is_submodule: bool,
    /// Unique slot index (`0` for root, `1..` for submodules) so GPUI element IDs never collide.
    pub(crate) ui_slot: usize,
    /// Shown regardless of a commit draft: always for the root repository, and for a submodule
    /// with changes, stashes, commits to sync or an operation (see
    /// [`submodule_has_panel_activity`]).
    pub(crate) shown_without_draft: bool,
}

impl PartialEq for GitRepoModel {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.summary, &other.summary)
            && Arc::ptr_eq(&self.history, &other.history)
            && Arc::ptr_eq(&self.stashes, &other.stashes)
            && self.root == other.root
            && self.section == other.section
            && self.collapse == other.collapse
            && self.commit_input == other.commit_input
            && self.operation_status == other.operation_status
            && self.selected == other.selected
            && self.pending_discard == other.pending_discard
            && self.repo_key == other.repo_key
            && self.title == other.title
            && self.is_submodule == other.is_submodule
            && self.ui_slot == other.ui_slot
            && self.shown_without_draft == other.shown_without_draft
    }
}

impl GitRepoModel {
    /// Returns the canonical repository root path owned by this section.
    pub(crate) fn root(&self) -> PathBuf {
        self.root.clone()
    }

    /// Whether the section is shown. Reads the commit draft, so a view calling this while
    /// rendering is redrawn when the draft changes.
    pub(crate) fn is_shown(&self, cx: &App) -> bool {
        self.shown_without_draft || !self.commit_input.read(cx).value().trim().is_empty()
    }
}

/// What the open diff shows, enough to accent its row in the Changes or History list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActiveDiffKey {
    pub(crate) repo_root: PathBuf,
    pub(crate) rel_path: String,
    pub(crate) staged: bool,
    pub(crate) untracked: bool,
    pub(crate) is_conflict: bool,
    pub(crate) commit_rev: Option<String>,
}

impl ActiveDiffKey {
    fn from_view(diff: &ActiveDiffView) -> Self {
        Self {
            repo_root: diff.repo_root.clone(),
            rel_path: diff.rel_path.clone(),
            staged: diff.staged,
            untracked: diff.untracked,
            is_conflict: diff.is_conflict,
            commit_rev: diff.commit_rev.clone(),
        }
    }

    /// Whether this diff shows the working-tree change at `rel_path` in `bucket`.
    pub(crate) fn shows_change(
        &self,
        repo_root: &Path,
        rel_path: &str,
        bucket: ChangeBucket,
    ) -> bool {
        let is_conflict = bucket == ChangeBucket::Conflicted;
        self.repo_root == repo_root
            && self.commit_rev.is_none()
            && self.rel_path == rel_path
            && self.is_conflict == is_conflict
            && (is_conflict
                || (self.staged == (bucket == ChangeBucket::Staged)
                    && self.untracked == (bucket == ChangeBucket::Untracked)))
    }

    /// Whether this diff shows the commit `hash` of the repository at `repo_root`.
    pub(crate) fn shows_commit(&self, repo_root: &Path, hash: &str) -> bool {
        self.repo_root == repo_root && self.commit_rev.as_deref() == Some(hash)
    }
}

impl GitPanelModel {
    pub(crate) fn from_workspace(ws: &CresoWorkspace) -> Self {
        let git = &ws.git;
        Self {
            repos: repos_from_workspace(ws),
            submodule_paths: git
                .submodules
                .iter()
                .map(|sub| sub.rel_path.clone())
                .collect(),
            has_project: ws.explorer.tree.is_some(),
            git_settings: ws.config.git.clone(),
            file_display: ws.config.file_display,
            icons: ws.file_icons(),
            worktree_active: git.worktree.root.is_some(),
            ai_commit_gen: git.ai_commit_gen,
            ai_commit_gen_repo: git.ai_commit_gen_repo.clone(),
            active_diff: git.active_diff.as_ref().map(ActiveDiffKey::from_view),
            focus_handle: ws.explorer.focus_handle.clone(),
        }
    }

    /// The sections shown right now (reads the submodules' commit drafts, see
    /// [`GitRepoModel::is_shown`]).
    pub(crate) fn shown_repos(&self, cx: &App) -> Vec<&GitRepoModel> {
        self.repos.iter().filter(|repo| repo.is_shown(cx)).collect()
    }

    pub(crate) fn is_active_change(
        &self,
        repo_root: &Path,
        rel_path: &str,
        bucket: ChangeBucket,
    ) -> bool {
        self.active_diff
            .as_ref()
            .is_some_and(|diff| diff.shows_change(repo_root, rel_path, bucket))
    }

    pub(crate) fn is_active_commit(&self, repo_root: &Path, hash: &str) -> bool {
        self.active_diff
            .as_ref()
            .is_some_and(|diff| diff.shows_commit(repo_root, hash))
    }

    /// Whether the AI commit-message spinner belongs to the repository at `repo_root`.
    pub(crate) fn ai_loading_for(&self, repo_root: &Path) -> bool {
        ai_loading_for(
            self.ai_commit_gen,
            self.ai_commit_gen_repo.as_deref(),
            repo_root,
        )
    }
}

fn ai_loading_for(state: AiCommitGenState, target: Option<&Path>, repo_root: &Path) -> bool {
    state.is_busy() && target.is_none_or(|target| target == repo_root)
}

/// The section title of the root repository: its folder name.
pub(crate) fn root_repo_title(root: &Path) -> String {
    root.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("Repository")
        .to_owned()
}

fn repos_from_workspace(ws: &CresoWorkspace) -> Vec<GitRepoModel> {
    let git = &ws.git;
    let (Some(root_repo), Some(root_summary)) = (&git.repo, &git.summary) else {
        return Vec::new();
    };
    let mut repos = Vec::with_capacity(git.submodules.len().saturating_add(1));
    repos.push(GitRepoModel {
        root: root_repo.root().to_path_buf(),
        summary: root_summary.clone(),
        history: git.history.clone(),
        stashes: git.stashes.clone(),
        section: git.section,
        collapse: git.collapse,
        commit_input: git.commit_input.clone(),
        operation_status: git.operation_status.clone(),
        selected: git.selected.clone(),
        pending_discard: git.pending_discard.clone(),
        repo_key: ROOT_REPO_KEY.to_owned(),
        title: root_repo_title(root_repo.root()),
        is_submodule: false,
        ui_slot: 0,
        shown_without_draft: true,
    });
    for (idx, sub) in git.submodules.iter().enumerate() {
        let operation_active_or_error = sub
            .operation_status
            .as_ref()
            .is_some_and(GitOperationStatus::is_active_or_error);
        repos.push(GitRepoModel {
            root: sub.repo.root().to_path_buf(),
            summary: sub.summary.clone(),
            history: sub.history.clone(),
            stashes: sub.stashes.clone(),
            section: sub.section,
            collapse: sub.collapse,
            commit_input: sub.commit_input.clone(),
            operation_status: sub.operation_status.clone(),
            selected: sub.selected.clone(),
            pending_discard: sub.pending_discard.clone(),
            repo_key: sub.rel_path.clone(),
            title: sub.rel_path.clone(),
            is_submodule: true,
            ui_slot: idx.saturating_add(1),
            shown_without_draft: submodule_has_panel_activity(
                &sub.summary,
                !sub.stashes.is_empty(),
                operation_active_or_error,
                false,
            ),
        });
    }
    // A stable sort, so hiding sections afterwards keeps the saved order.
    if let Some(saved) = ws.saved_workspace_git_panel_state() {
        saved.sort_by_order(&mut repos, |repo| repo.repo_key.as_str());
    }
    repos
}

#[cfg(test)]
mod tests;
