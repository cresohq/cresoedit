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

use creso_core::{FileDisplay, GitSettings};
use creso_git::{CommitNode, RepoSummary, StashEntry, UntrustedRepository};
use gpui_kit::component::input::TextareaState;
use gpui_kit::{App, Entity, FocusHandle};

use super::{
    ActiveDiffView, AiCommitGenState, ChangeBucket, GitChangeKey, GitOperationStatus,
    GitPanelCollapseState, GitPanelSection, PendingDiscard,
};
use creso_ui_shared::file_icon_view::FileIcons;

/// The Git sidebar as last pushed by the workspace.
#[derive(Debug, Clone, PartialEq)]
pub struct GitPanelModel {
    /// The root repository first, then every discovered submodule, in the saved section order.
    /// Empty when the project has no repository.
    pub repos: Vec<GitRepoModel>,
    /// Discovered submodule paths in discovery order (the root's `SUBMODULES` group).
    pub submodule_paths: Vec<String>,
    /// A project folder is open (picks the empty-state message).
    pub has_project: bool,
    /// The project has a repository, but Git refuses to open it.
    pub untrusted: Option<Arc<UntrustedRepository>>,
    pub git_settings: GitSettings,
    pub file_display: FileDisplay,
    pub icons: FileIcons,
    /// A worktree session is active (conflict review is disabled).
    pub worktree_active: bool,
    pub ai_commit_gen: AiCommitGenState,
    pub ai_commit_gen_repo: Option<PathBuf>,
    pub active_diff: Option<ActiveDiffKey>,
    pub focus_handle: FocusHandle,
}

/// One repository section (the root repository or a submodule).
#[derive(Debug, Clone)]
pub struct GitRepoModel {
    /// Canonical repository root.
    pub root: PathBuf,
    pub summary: Arc<RepoSummary>,
    pub history: Arc<Vec<CommitNode>>,
    pub stashes: Arc<Vec<StashEntry>>,
    pub section: GitPanelSection,
    pub collapse: GitPanelCollapseState,
    pub commit_input: Entity<TextareaState>,
    pub operation_status: Option<GitOperationStatus>,
    pub selected: HashSet<GitChangeKey>,
    pub pending_discard: Option<PendingDiscard>,
    /// Stable key within the workspace (`""` for root repo, relative path for submodules).
    pub repo_key: String,
    pub title: String,
    pub is_submodule: bool,
    /// Unique slot index (`0` for root, `1..` for submodules) so GPUI element IDs never collide.
    pub ui_slot: usize,
    /// Shown regardless of a commit draft: always for the root repository, and for a submodule
    /// with changes, stashes, commits to sync or an operation (see
    /// [`super::submodules::submodule_has_panel_activity`]).
    pub shown_without_draft: bool,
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
    pub fn root(&self) -> PathBuf {
        self.root.clone()
    }

    /// Whether the section is shown. Reads the commit draft, so a view calling this while
    /// rendering is redrawn when the draft changes.
    pub fn is_shown(&self, cx: &App) -> bool {
        self.shown_without_draft || !self.commit_input.read(cx).value().trim().is_empty()
    }
}

/// What the open diff shows, enough to accent its row in the Changes or History list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveDiffKey {
    pub repo_root: PathBuf,
    pub rel_path: String,
    pub staged: bool,
    pub untracked: bool,
    pub is_conflict: bool,
    pub commit_rev: Option<String>,
}

impl ActiveDiffKey {
    pub fn from_view(diff: &ActiveDiffView) -> Self {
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
    pub fn shows_change(&self, repo_root: &Path, rel_path: &str, bucket: ChangeBucket) -> bool {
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
    pub fn shows_commit(&self, repo_root: &Path, hash: &str) -> bool {
        self.repo_root == repo_root && self.commit_rev.as_deref() == Some(hash)
    }
}

impl GitPanelModel {
    /// The sections shown right now (reads the submodules' commit drafts, see
    /// [`GitRepoModel::is_shown`]).
    pub fn shown_repos(&self, cx: &App) -> Vec<&GitRepoModel> {
        self.repos.iter().filter(|repo| repo.is_shown(cx)).collect()
    }

    pub fn is_active_change(&self, repo_root: &Path, rel_path: &str, bucket: ChangeBucket) -> bool {
        self.active_diff
            .as_ref()
            .is_some_and(|diff| diff.shows_change(repo_root, rel_path, bucket))
    }

    pub fn is_active_commit(&self, repo_root: &Path, hash: &str) -> bool {
        self.active_diff
            .as_ref()
            .is_some_and(|diff| diff.shows_commit(repo_root, hash))
    }

    /// Whether the AI commit-message spinner belongs to the repository at `repo_root`.
    pub fn ai_loading_for(&self, repo_root: &Path) -> bool {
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
pub fn root_repo_title(root: &Path) -> String {
    root.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("Repository")
        .to_owned()
}

#[cfg(test)]
mod tests;
