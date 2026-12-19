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
        unborn: false,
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
