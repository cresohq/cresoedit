//! Multi-repository submodule state, visibility predicates, and scoped GPUI ID helpers.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use creso_git::{
    BranchInfo, CommitNode, GitIdentity, GitRepo, RepoSummary, StashEntry, StatusEntry,
};
use creso_kit::Entity;
use creso_kit::component::input::TextareaState;

use super::{
    ChangeBucket, GitChangeKey, GitOperationStatus, GitPanelCollapseState, GitPanelSection,
    PendingDiscard,
};

/// One row in the collapsible `SUBMODULES` catalog under a parent repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmoduleGroupItem {
    /// Initialized submodule with no unstaged/untracked parent gitlink change.
    Clean {
        /// Forward-slash path relative to the parent repository.
        path: String,
    },
    /// Parent gitlink appears in unstaged or untracked changes (stage/discard apply).
    Changed {
        bucket: ChangeBucket,
        entry: StatusEntry,
    },
}

/// Builds the root repo `SUBMODULES` catalog: every discovered submodule, overlaying unstaged /
/// untracked parent gitlink status when present so clean modules stay visible for Open.
#[must_use]
pub fn root_submodule_group_items(
    discovered_rel_paths: &[String],
    summary: &RepoSummary,
) -> Vec<SubmoduleGroupItem> {
    let mut status_by_path: HashMap<String, (ChangeBucket, StatusEntry)> = HashMap::new();
    for entry in &summary.unstaged {
        if entry.is_submodule {
            status_by_path.insert(entry.path.clone(), (ChangeBucket::Unstaged, entry.clone()));
        }
    }
    for entry in &summary.untracked {
        if entry.is_submodule {
            status_by_path
                .entry(entry.path.clone())
                .or_insert_with(|| (ChangeBucket::Untracked, entry.clone()));
        }
    }

    let mut paths = Vec::with_capacity(discovered_rel_paths.len().max(status_by_path.len()));
    let mut seen = HashSet::new();
    for path in discovered_rel_paths {
        if seen.insert(path.clone()) {
            paths.push(path.clone());
        }
    }
    for path in status_by_path.keys() {
        if seen.insert(path.clone()) {
            paths.push(path.clone());
        }
    }

    paths
        .into_iter()
        .map(|path| match status_by_path.remove(&path) {
            Some((bucket, entry)) => SubmoduleGroupItem::Changed { bucket, entry },
            None => SubmoduleGroupItem::Clean { path },
        })
        .collect()
}

/// Unstaged/untracked submodule gitlinks for nested (non-root) repo sections.
#[must_use]
pub fn status_submodule_group_items(summary: &RepoSummary) -> Vec<SubmoduleGroupItem> {
    let mut items = Vec::new();
    for entry in &summary.unstaged {
        if entry.is_submodule {
            items.push(SubmoduleGroupItem::Changed {
                bucket: ChangeBucket::Unstaged,
                entry: entry.clone(),
            });
        }
    }
    for entry in &summary.untracked {
        if entry.is_submodule {
            items.push(SubmoduleGroupItem::Changed {
                bucket: ChangeBucket::Untracked,
                entry: entry.clone(),
            });
        }
    }
    items
}

/// Per-submodule Git state preserved across refreshes inside the workspace.
#[derive(Debug)]
pub struct SubmoduleGitState {
    /// Forward-slash path relative to the top-level workspace repository (e.g., `packages/shared`).
    pub rel_path: String,
    pub repo: GitRepo,
    /// Shared with the Git panel's pushed model, which compares it by pointer.
    pub summary: Arc<RepoSummary>,
    pub branches: Vec<BranchInfo>,
    pub identity: Option<GitIdentity>,
    pub history: Arc<Vec<CommitNode>>,
    pub stashes: Arc<Vec<StashEntry>>,
    pub section: GitPanelSection,
    pub collapse: GitPanelCollapseState,
    pub commit_input: Entity<TextareaState>,
    pub operation_status: Option<GitOperationStatus>,
    pub selected: HashSet<GitChangeKey>,
    pub selection_anchor: Option<GitChangeKey>,
    pub pending_discard: Option<PendingDiscard>,
}

/// Drag payload when reordering repository/submodule sections in the multi-repo Git sidebar.
#[derive(Clone)]
pub(super) struct DraggedGitRepoSection {
    pub repo_key: String,
    pub label: String,
}

/// Background refresh snapshot for one discovered submodule repository.
#[derive(Debug)]
pub struct SubmoduleRefreshSnapshot {
    pub rel_path: String,
    pub repo: GitRepo,
    pub summary: RepoSummary,
    pub branches: Vec<BranchInfo>,
    pub identity: Option<GitIdentity>,
    pub history: Vec<CommitNode>,
    pub stashes: Vec<StashEntry>,
}

/// Combines a repo slot (`0` for root, `1..` for submodules) and a per-list row index into a
/// collision-free GPUI element ID integer.
#[must_use]
pub const fn scoped_row_id(slot: usize, index: usize) -> usize {
    (slot << 20) ^ index
}

/// Returns whether a submodule repository should render its own full Git section in the sidebar.
///
/// A submodule stays hidden while completely clean & synced (including clean detached-HEAD
/// submodules), and immediately surfaces when it has working-tree/staged/untracked/conflicted
/// changes, a merge/rebase in progress, commits ahead/behind upstream, an unpublished local
/// branch, stashes, a queued/running/cancelled operation notice, or a typed commit draft.
/// A failed operation does not keep it open: its error is shown in the Git error modal.
#[must_use]
pub const fn submodule_has_panel_activity(
    summary: &RepoSummary,
    has_stashes: bool,
    operation_notice: bool,
    has_commit_draft: bool,
) -> bool {
    summary.total_changes() > 0
        || summary.in_merge
        || summary.in_rebase
        || summary.ahead > 0
        || summary.behind > 0
        || (!summary.detached && summary.upstream.is_none())
        || has_stashes
        || operation_notice
        || has_commit_draft
}

/// Extracts all submodule relative paths reported by a parent [`RepoSummary`].
#[must_use]
pub fn collect_submodule_paths_from_summary(summary: &RepoSummary) -> Vec<String> {
    let mut paths = Vec::new();
    for entry in summary
        .conflicted
        .iter()
        .chain(&summary.staged)
        .chain(&summary.unstaged)
        .chain(&summary.untracked)
    {
        if entry.is_submodule && !paths.contains(&entry.path) {
            paths.push(entry.path.clone());
        }
    }
    paths
}

/// Counts total Git changes across the root repository and discovered submodules without
/// double-counting dirty submodule files that also mark the parent gitlink modified.
#[must_use]
pub fn total_workspace_git_changes(
    root: &RepoSummary,
    submodules: &[(&str, &RepoSummary)],
) -> usize {
    let count_non_sub = |summary: &RepoSummary| -> usize {
        summary
            .conflicted
            .iter()
            .chain(&summary.staged)
            .chain(&summary.unstaged)
            .chain(&summary.untracked)
            .filter(|entry| !entry.is_submodule)
            .count()
    };

    let mut total = count_non_sub(root);
    let mut dirty_sub_paths = HashSet::new();
    for (rel_path, sub_summary) in submodules {
        let sub_changes = count_non_sub(sub_summary);
        total += sub_changes;
        if sub_changes > 0 {
            dirty_sub_paths.insert(*rel_path);
        }
    }

    // Include parent gitlink entries whose submodule working tree itself has no local file changes
    // (for example, a submodule whose committed HEAD pointer moved relative to the parent).
    for entry in root
        .conflicted
        .iter()
        .chain(&root.staged)
        .chain(&root.unstaged)
        .chain(&root.untracked)
    {
        if entry.is_submodule && !dirty_sub_paths.contains(entry.path.as_str()) {
            total += 1;
        }
    }

    total
}

/// Resolves the deepest matching repository root (submodule before parent) that contains `path`.
#[must_use]
pub fn pick_repo_root_for_file<'a>(
    path: &Path,
    root_repo: Option<&'a Path>,
    submodule_roots: impl IntoIterator<Item = &'a Path>,
) -> Option<&'a Path> {
    let best_submodule = submodule_roots
        .into_iter()
        .filter(|sub_root| path.starts_with(sub_root))
        .max_by_key(|sub_root| sub_root.components().count());

    best_submodule.or_else(|| root_repo.filter(|root| path.starts_with(root)))
}

#[cfg(test)]
mod tests;
