//! Multi-repository submodule state, visibility predicates, and scoped GPUI ID helpers.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use creso_git::{
    BranchInfo, CommitNode, GitIdentity, GitRepo, RepoSummary, StashEntry, StatusEntry,
};
use gpui_kit::Entity;
use gpui_kit::component::input::TextareaState;

use super::{
    ChangeBucket, GitChangeKey, GitOperationStatus, GitPanelCollapseState, GitPanelSection,
    PendingDiscard,
};

/// One row in the collapsible `SUBMODULES` catalog under a parent repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SubmoduleGroupItem {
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
pub(crate) fn root_submodule_group_items(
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
pub(crate) fn status_submodule_group_items(summary: &RepoSummary) -> Vec<SubmoduleGroupItem> {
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

/// Per-submodule Git state preserved across refreshes inside [`crate::workspace::CresoWorkspace`].
pub(crate) struct SubmoduleGitState {
    /// Forward-slash path relative to the top-level workspace repository (e.g., `packages/shared`).
    pub(crate) rel_path: String,
    pub(crate) repo: GitRepo,
    pub(crate) summary: RepoSummary,
    pub(crate) branches: Vec<BranchInfo>,
    pub(crate) identity: Option<GitIdentity>,
    pub(crate) history: Vec<CommitNode>,
    pub(crate) stashes: Vec<StashEntry>,
    pub(crate) section: GitPanelSection,
    pub(crate) collapse: GitPanelCollapseState,
    pub(crate) commit_input: Entity<TextareaState>,
    pub(crate) operation_status: Option<GitOperationStatus>,
    pub(crate) selected: HashSet<GitChangeKey>,
    pub(crate) selection_anchor: Option<GitChangeKey>,
    pub(crate) pending_discard: Option<PendingDiscard>,
}

/// Borrowed view over either the root repository or a submodule repository for shared Git UI rendering.
pub(crate) struct GitRepoView<'a> {
    pub(crate) repo: &'a GitRepo,
    pub(crate) summary: &'a RepoSummary,
    pub(crate) history: &'a [CommitNode],
    pub(crate) stashes: &'a [StashEntry],
    pub(crate) section: GitPanelSection,
    pub(crate) collapse: GitPanelCollapseState,
    pub(crate) commit_input: &'a Entity<TextareaState>,
    pub(crate) operation_status: Option<&'a GitOperationStatus>,
    pub(crate) selected: &'a HashSet<GitChangeKey>,
    pub(crate) pending_discard: Option<&'a PendingDiscard>,
    /// Stable key within the workspace (`""` for root repo, relative path for submodules).
    pub(crate) repo_key: String,
    pub(crate) title: String,
    pub(crate) is_submodule: bool,
    /// Unique slot index (`0` for root, `1..` for submodules) so GPUI element IDs never collide.
    pub(crate) ui_slot: usize,
}

/// Drag payload when reordering repository/submodule sections in the multi-repo Git sidebar.
#[derive(Clone)]
pub(crate) struct DraggedGitRepoSection {
    pub(crate) repo_key: String,
    pub(crate) label: String,
}

impl GitRepoView<'_> {
    /// Returns the canonical repository root path owned by this view.
    pub(crate) fn root(&self) -> PathBuf {
        self.repo.root().to_path_buf()
    }
}

/// Background refresh snapshot for one discovered submodule repository.
pub(crate) struct SubmoduleRefreshSnapshot {
    pub(crate) rel_path: String,
    pub(crate) repo: GitRepo,
    pub(crate) summary: RepoSummary,
    pub(crate) branches: Vec<BranchInfo>,
    pub(crate) identity: Option<GitIdentity>,
    pub(crate) history: Vec<CommitNode>,
    pub(crate) stashes: Vec<StashEntry>,
}

/// Combines a repo slot (`0` for root, `1..` for submodules) and a per-list row index into a
/// collision-free GPUI element ID integer.
#[must_use]
pub(crate) const fn scoped_row_id(slot: usize, index: usize) -> usize {
    (slot << 20) ^ index
}

/// Returns whether a submodule repository should render its own full Git section in the sidebar.
///
/// A submodule stays hidden while completely clean & synced (including clean detached-HEAD
/// submodules), and immediately surfaces when it has working-tree/staged/untracked/conflicted
/// changes, a merge/rebase in progress, commits ahead/behind upstream, an unpublished local
/// branch, stashes, an active/errored operation, or a typed commit draft.
#[must_use]
pub(crate) const fn submodule_has_panel_activity(
    summary: &RepoSummary,
    has_stashes: bool,
    operation_active_or_error: bool,
    has_commit_draft: bool,
) -> bool {
    summary.total_changes() > 0
        || summary.in_merge
        || summary.in_rebase
        || summary.ahead > 0
        || summary.behind > 0
        || (!summary.detached && summary.upstream.is_none())
        || has_stashes
        || operation_active_or_error
        || has_commit_draft
}

/// Extracts all submodule relative paths reported by a parent [`RepoSummary`].
#[must_use]
pub(crate) fn collect_submodule_paths_from_summary(summary: &RepoSummary) -> Vec<String> {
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
pub(crate) fn total_workspace_git_changes(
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
pub(crate) fn pick_repo_root_for_file<'a>(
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
mod tests {
    use std::path::{Path, PathBuf};

    use creso_git::{FileChangeKind, RepoSummary, StatusEntry};

    use super::{
        SubmoduleGroupItem, collect_submodule_paths_from_summary, pick_repo_root_for_file,
        root_submodule_group_items, scoped_row_id, status_submodule_group_items,
        submodule_has_panel_activity, total_workspace_git_changes,
    };
    use crate::git_panel::ChangeBucket;

    fn base_summary() -> RepoSummary {
        RepoSummary {
            repo_root: PathBuf::new(),
            branch: String::from("main"),
            detached: false,
            upstream: Some(String::from("origin/main")),
            ahead: 0,
            behind: 0,
            staged: Vec::new(),
            unstaged: Vec::new(),
            untracked: Vec::new(),
            conflicted: Vec::new(),
            in_merge: false,
            in_rebase: false,
        }
    }

    fn entry(path: &str, is_submodule: bool) -> StatusEntry {
        StatusEntry {
            path: path.to_owned(),
            original_path: None,
            kind: FileChangeKind::Modified,
            is_submodule,
        }
    }

    #[test]
    fn clean_synced_or_detached_submodule_is_hidden() {
        let synced = base_summary();
        assert!(!submodule_has_panel_activity(&synced, false, false, false));

        let clean_detached = RepoSummary {
            detached: true,
            upstream: None,
            ..base_summary()
        };
        assert!(!submodule_has_panel_activity(
            &clean_detached,
            false,
            false,
            false
        ));
    }

    #[test]
    fn dirty_ahead_behind_unpublished_or_stashed_submodule_is_shown() {
        let dirty = RepoSummary {
            unstaged: vec![entry("src/lib.rs", false)],
            ..base_summary()
        };
        assert!(submodule_has_panel_activity(&dirty, false, false, false));

        let ahead = RepoSummary {
            ahead: 1,
            ..base_summary()
        };
        assert!(submodule_has_panel_activity(&ahead, false, false, false));

        let behind = RepoSummary {
            behind: 2,
            ..base_summary()
        };
        assert!(submodule_has_panel_activity(&behind, false, false, false));

        let unpublished = RepoSummary {
            upstream: None,
            ..base_summary()
        };
        assert!(submodule_has_panel_activity(
            &unpublished,
            false,
            false,
            false
        ));

        let clean = base_summary();
        assert!(submodule_has_panel_activity(&clean, true, false, false));
        assert!(submodule_has_panel_activity(&clean, false, true, false));
        assert!(submodule_has_panel_activity(&clean, false, false, true));
    }

    #[test]
    fn counts_workspace_changes_without_double_counting_dirty_submodules() {
        let root = RepoSummary {
            unstaged: vec![
                entry("README.md", false),
                entry("packages/dirty", true),
                entry("packages/bumped", true),
            ],
            ..base_summary()
        };
        let sub_dirty = RepoSummary {
            unstaged: vec![entry("a.rs", false), entry("b.rs", false)],
            ..base_summary()
        };
        let sub_bumped = base_summary();

        // 1 root file + 2 files in packages/dirty + 1 clean gitlink bump for packages/bumped = 4
        let total = total_workspace_git_changes(
            &root,
            &[
                ("packages/dirty", &sub_dirty),
                ("packages/bumped", &sub_bumped),
            ],
        );
        assert_eq!(total, 4);
    }

    #[test]
    fn collects_deduplicated_submodule_paths_from_summary() {
        let summary = RepoSummary {
            staged: vec![entry("libs/a", true), entry("src/main.rs", false)],
            unstaged: vec![entry("libs/a", true), entry("libs/b", true)],
            ..base_summary()
        };
        assert_eq!(
            collect_submodule_paths_from_summary(&summary),
            vec!["libs/a", "libs/b"]
        );
    }

    #[test]
    fn picks_deepest_submodule_root_for_file() {
        let root = Path::new("/repo");
        let sub = Path::new("/repo/packages/sub");
        let nested = Path::new("/repo/packages/sub/vendor/nested");

        assert_eq!(
            pick_repo_root_for_file(Path::new("/repo/src/main.rs"), Some(root), [sub, nested]),
            Some(root)
        );
        assert_eq!(
            pick_repo_root_for_file(
                Path::new("/repo/packages/sub/lib.rs"),
                Some(root),
                [sub, nested]
            ),
            Some(sub)
        );
        assert_eq!(
            pick_repo_root_for_file(
                Path::new("/repo/packages/sub/vendor/nested/mod.rs"),
                Some(root),
                [sub, nested]
            ),
            Some(nested)
        );
    }

    #[test]
    fn scoped_row_id_separates_slots_and_indices() {
        assert_ne!(scoped_row_id(0, 0), scoped_row_id(1, 0));
        assert_ne!(scoped_row_id(1, 0), scoped_row_id(1, 1));
    }

    #[test]
    fn root_submodule_catalog_lists_clean_and_overlays_unstaged_status() {
        let discovered = vec![
            String::from("packages/clean"),
            String::from("packages/dirty"),
            String::from("vendor/tool"),
        ];
        let summary = RepoSummary {
            unstaged: vec![entry("packages/dirty", true)],
            untracked: vec![entry("orphan-sub", true)],
            ..base_summary()
        };

        let items = root_submodule_group_items(&discovered, &summary);
        assert_eq!(
            items,
            vec![
                SubmoduleGroupItem::Clean {
                    path: String::from("packages/clean"),
                },
                SubmoduleGroupItem::Changed {
                    bucket: ChangeBucket::Unstaged,
                    entry: entry("packages/dirty", true),
                },
                SubmoduleGroupItem::Clean {
                    path: String::from("vendor/tool"),
                },
                SubmoduleGroupItem::Changed {
                    bucket: ChangeBucket::Untracked,
                    entry: entry("orphan-sub", true),
                },
            ]
        );
    }

    #[test]
    fn status_submodule_group_keeps_only_unstaged_and_untracked() {
        let summary = RepoSummary {
            staged: vec![entry("libs/staged", true)],
            unstaged: vec![entry("libs/a", true)],
            untracked: vec![entry("libs/b", true)],
            ..base_summary()
        };
        assert_eq!(
            status_submodule_group_items(&summary),
            vec![
                SubmoduleGroupItem::Changed {
                    bucket: ChangeBucket::Unstaged,
                    entry: entry("libs/a", true),
                },
                SubmoduleGroupItem::Changed {
                    bucket: ChangeBucket::Untracked,
                    entry: entry("libs/b", true),
                },
            ]
        );
    }
}
