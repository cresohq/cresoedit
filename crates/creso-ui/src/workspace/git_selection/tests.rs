use std::collections::HashSet;
use std::path::PathBuf;

use creso_git::{FileChangeKind, RepoSummary, StatusEntry};

use super::optimistic::{
    optimistically_stage_all, optimistically_stage_paths, optimistically_unstage_all,
    optimistically_unstage_paths,
};
use super::{
    git_key_absolute_paths, ordered_git_keys, resolve_git_row_action_targets,
    resolve_git_unstage_row_paths, select_git_key_range,
};
use crate::git_panel::{ChangeBucket, GitChangeKey};

fn key(path: &str, bucket: ChangeBucket) -> GitChangeKey {
    GitChangeKey {
        path: path.to_owned(),
        bucket,
    }
}

fn entry(path: &str, kind: FileChangeKind) -> StatusEntry {
    StatusEntry {
        path: path.to_owned(),
        original_path: None,
        kind,
        is_submodule: false,
    }
}

fn submodule(path: &str, kind: FileChangeKind) -> StatusEntry {
    StatusEntry {
        path: path.to_owned(),
        original_path: None,
        kind,
        is_submodule: true,
    }
}

fn empty_summary() -> RepoSummary {
    RepoSummary {
        repo_root: PathBuf::from("/tmp/repo"),
        branch: String::from("main"),
        detached: false,
        upstream: None,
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

#[test]
fn stage_header_moves_only_visible_files_in_its_group() {
    let mut summary = empty_summary();
    let module = submodule("vendor/lib", FileChangeKind::Modified);
    summary.unstaged = vec![
        entry("edited", FileChangeKind::Modified),
        entry("removed", FileChangeKind::Deleted),
        module.clone(),
    ];
    summary.untracked = vec![entry("new", FileChangeKind::Untracked)];

    let mut changes = summary.clone();
    let paths = ChangeBucket::Unstaged.stage_paths(&changes);
    assert_eq!(paths, ["edited", "removed"]);
    optimistically_stage_paths(&mut changes, &paths);
    assert_eq!(changes.untracked, summary.untracked);
    assert_eq!(changes.unstaged, [module]);
    assert_eq!(changes.staged.len(), 2);

    let paths = ChangeBucket::Untracked.stage_paths(&summary);
    assert_eq!(paths, ["new"]);
    let untouched = summary.unstaged.clone();
    optimistically_stage_paths(&mut summary, &paths);
    assert_eq!(summary.unstaged, untouched);
    assert_eq!(summary.untracked.len(), 0);
    assert_eq!(summary.staged, [entry("new", FileChangeKind::Added)]);
}

#[test]
fn ordered_keys_follow_bucket_order() {
    let mut summary = empty_summary();
    summary.conflicted = vec![entry("c.rs", FileChangeKind::Conflicted)];
    summary.staged = vec![entry("s.rs", FileChangeKind::Modified)];
    summary.unstaged = vec![entry("u.rs", FileChangeKind::Modified)];
    summary.untracked = vec![entry("n.rs", FileChangeKind::Untracked)];
    let keys = ordered_git_keys(&summary);
    assert_eq!(
        keys,
        vec![
            key("c.rs", ChangeBucket::Conflicted),
            key("s.rs", ChangeBucket::Staged),
            key("u.rs", ChangeBucket::Unstaged),
            key("n.rs", ChangeBucket::Untracked),
        ]
    );
}

#[test]
fn ordered_keys_keep_staged_submodules_in_staged_and_append_unstaged_submodules() {
    let mut summary = empty_summary();
    summary.staged = vec![
        submodule("vendor/lib", FileChangeKind::Modified),
        entry("app.rs", FileChangeKind::Modified),
    ];
    summary.unstaged = vec![
        entry("main.rs", FileChangeKind::Modified),
        submodule("deps/tool", FileChangeKind::Modified),
    ];
    let keys = ordered_git_keys(&summary);
    assert_eq!(
        keys,
        vec![
            key("vendor/lib", ChangeBucket::Staged),
            key("app.rs", ChangeBucket::Staged),
            key("main.rs", ChangeBucket::Unstaged),
            key("deps/tool", ChangeBucket::Unstaged),
        ]
    );
}

#[test]
fn range_select_forward_and_backward() {
    let ordered = vec![
        key("a", ChangeBucket::Staged),
        key("b", ChangeBucket::Staged),
        key("c", ChangeBucket::Staged),
        key("d", ChangeBucket::Unstaged),
    ];
    let anchor = key("b", ChangeBucket::Staged);
    let target = key("d", ChangeBucket::Unstaged);
    let (selected, new_anchor) = select_git_key_range(&ordered, Some(&anchor), &target);
    assert_eq!(new_anchor, anchor);
    assert_eq!(selected.len(), 3);
    assert!(selected.contains(&key("b", ChangeBucket::Staged)));
    assert!(selected.contains(&key("c", ChangeBucket::Staged)));
    assert!(selected.contains(&key("d", ChangeBucket::Unstaged)));

    let (selected, _) = select_git_key_range(&ordered, Some(&target), &anchor);
    assert_eq!(selected.len(), 3);
}

#[test]
fn range_select_without_anchor_selects_target() {
    let ordered = vec![
        key("a", ChangeBucket::Staged),
        key("b", ChangeBucket::Staged),
    ];
    let target = key("b", ChangeBucket::Staged);
    let (selected, new_anchor) = select_git_key_range(&ordered, None, &target);
    assert_eq!(selected, HashSet::from([target.clone()]));
    assert_eq!(new_anchor, target);
}

#[test]
fn range_select_unknown_anchor_falls_back_to_target() {
    let ordered = vec![
        key("a", ChangeBucket::Staged),
        key("b", ChangeBucket::Staged),
    ];
    let stale = key("gone", ChangeBucket::Staged);
    let target = key("b", ChangeBucket::Staged);
    let (selected, new_anchor) = select_git_key_range(&ordered, Some(&stale), &target);
    assert_eq!(selected, HashSet::from([target]));
    assert_eq!(new_anchor, stale);
}

#[test]
fn row_action_applies_to_all_compatible_selected_files_when_clicked_is_selected() {
    let selected = HashSet::from([
        key("a.rs", ChangeBucket::Unstaged),
        key("b.rs", ChangeBucket::Untracked),
        key("c.rs", ChangeBucket::Staged),
    ]);

    // Clicking `+` on a selected unstaged/untracked row targets all selected unstaged+untracked rows.
    let targets = resolve_git_row_action_targets(&key("a.rs", ChangeBucket::Unstaged), &selected);
    assert_eq!(
        targets,
        vec![
            key("a.rs", ChangeBucket::Unstaged),
            key("b.rs", ChangeBucket::Untracked),
        ]
    );

    // Clicking `−` on a selected staged row targets only selected staged rows.
    let staged_targets =
        resolve_git_row_action_targets(&key("c.rs", ChangeBucket::Staged), &selected);
    assert_eq!(staged_targets, vec![key("c.rs", ChangeBucket::Staged)]);

    // Clicking `+` on an unselected row targets ONLY that single row.
    let single =
        resolve_git_row_action_targets(&key("other.rs", ChangeBucket::Unstaged), &selected);
    assert_eq!(single, vec![key("other.rs", ChangeBucket::Unstaged)]);
}

#[test]
fn optimistic_stage_moves_unstaged_and_untracked_into_staged() {
    let mut summary = empty_summary();
    summary.unstaged = vec![entry("a.rs", FileChangeKind::Modified)];
    summary.untracked = vec![entry("b.rs", FileChangeKind::Untracked)];
    summary.staged = vec![entry("keep.rs", FileChangeKind::Modified)];

    optimistically_stage_paths(&mut summary, &[String::from("a.rs"), String::from("b.rs")]);

    assert_eq!(summary.unstaged, Vec::<StatusEntry>::new());
    assert_eq!(summary.untracked, Vec::<StatusEntry>::new());
    assert_eq!(summary.staged.len(), 3);
    assert!(
        summary
            .staged
            .iter()
            .any(|e| e.path == "a.rs" && e.kind == FileChangeKind::Modified)
    );
    assert!(
        summary
            .staged
            .iter()
            .any(|e| e.path == "b.rs" && e.kind == FileChangeKind::Added)
    );
    assert!(summary.staged.iter().any(|e| e.path == "keep.rs"));
}

#[test]
fn optimistic_unstage_splits_added_to_untracked_and_modified_to_unstaged() {
    let mut summary = empty_summary();
    summary.staged = vec![
        entry("new.rs", FileChangeKind::Added),
        entry("edit.rs", FileChangeKind::Modified),
    ];

    optimistically_unstage_paths(
        &mut summary,
        &[String::from("new.rs"), String::from("edit.rs")],
    );

    assert_eq!(summary.staged, Vec::<StatusEntry>::new());
    assert_eq!(
        summary.untracked,
        vec![entry("new.rs", FileChangeKind::Untracked)]
    );
    assert_eq!(
        summary.unstaged,
        vec![entry("edit.rs", FileChangeKind::Modified)]
    );
}

#[test]
fn optimistic_stage_all_and_unstage_all_round_trip_lists() {
    let mut summary = empty_summary();
    summary.unstaged = vec![entry("a.rs", FileChangeKind::Modified)];
    summary.untracked = vec![entry("b.rs", FileChangeKind::Untracked)];

    optimistically_stage_all(&mut summary);
    assert_eq!(summary.unstaged, Vec::<StatusEntry>::new());
    assert_eq!(summary.untracked, Vec::<StatusEntry>::new());
    assert_eq!(summary.staged.len(), 2);

    optimistically_unstage_all(&mut summary);
    assert_eq!(summary.staged, Vec::<StatusEntry>::new());
    assert_eq!(
        summary.unstaged,
        vec![entry("a.rs", FileChangeKind::Modified)]
    );
    assert_eq!(
        summary.untracked,
        vec![entry("b.rs", FileChangeKind::Untracked)]
    );
}

#[test]
fn optimistic_stage_unknown_path_is_noop() {
    let mut summary = empty_summary();
    summary.unstaged = vec![entry("a.rs", FileChangeKind::Modified)];
    optimistically_stage_paths(&mut summary, &[String::from("missing.rs")]);
    assert_eq!(
        summary.unstaged,
        vec![entry("a.rs", FileChangeKind::Modified)]
    );
    assert_eq!(summary.staged, Vec::<StatusEntry>::new());
}

fn entry_with_origin(path: &str, original_path: &str, kind: FileChangeKind) -> StatusEntry {
    StatusEntry {
        path: path.to_owned(),
        original_path: Some(original_path.to_owned()),
        kind,
        is_submodule: false,
    }
}

#[test]
fn unstage_row_action_carries_both_paths_for_single_and_multi_selected_renames_only() {
    let mut summary = empty_summary();
    summary.staged = vec![
        entry_with_origin("b c.txt", "a.txt", FileChangeKind::Renamed),
        entry_with_origin("d.txt", "c.txt", FileChangeKind::Renamed),
        entry_with_origin("copy.txt", "src.txt", FileChangeKind::Copied),
        entry("src.txt", FileChangeKind::Modified),
        entry("unrelated.txt", FileChangeKind::Modified),
    ];
    summary.unstaged = vec![entry("work.txt", FileChangeKind::Modified)];

    let empty = HashSet::new();
    // Single click on a staged rename restores both destination and source.
    let (display, restore) = resolve_git_unstage_row_paths(
        Some(&summary),
        &key("b c.txt", ChangeBucket::Staged),
        &empty,
    );
    assert_eq!(display, ["b c.txt"]);
    assert_eq!(restore, ["b c.txt", "a.txt"]);

    // Single click on a staged copy restores only the copied destination, not its source.
    let (display, restore) = resolve_git_unstage_row_paths(
        Some(&summary),
        &key("copy.txt", ChangeBucket::Staged),
        &empty,
    );
    assert_eq!(display, ["copy.txt"]);
    assert_eq!(restore, ["copy.txt"]);

    // Multi-selection containing two renames, a copy, and an unrelated unstaged file.
    let selected = HashSet::from([
        key("b c.txt", ChangeBucket::Staged),
        key("d.txt", ChangeBucket::Staged),
        key("copy.txt", ChangeBucket::Staged),
        key("work.txt", ChangeBucket::Unstaged),
    ]);
    let (display, restore) = resolve_git_unstage_row_paths(
        Some(&summary),
        &key("b c.txt", ChangeBucket::Staged),
        &selected,
    );
    assert_eq!(display, ["b c.txt", "copy.txt", "d.txt"]);
    assert_eq!(restore, ["b c.txt", "a.txt", "copy.txt", "d.txt", "c.txt"]);

    // Clicking an unselected staged rename targets only that rename.
    let single_selection = HashSet::from([key("b c.txt", ChangeBucket::Staged)]);
    let (display, restore) = resolve_git_unstage_row_paths(
        Some(&summary),
        &key("d.txt", ChangeBucket::Staged),
        &single_selection,
    );
    assert_eq!(display, ["d.txt"]);
    assert_eq!(restore, ["d.txt", "c.txt"]);
}

#[test]
fn optimistic_unstage_restores_rename_source_as_deleted_and_keeps_copy_source_staged() {
    let mut summary = empty_summary();
    summary.staged = vec![
        entry_with_origin("b c.txt", "a.txt", FileChangeKind::Renamed),
        entry_with_origin("copy.txt", "src.txt", FileChangeKind::Copied),
        entry("src.txt", FileChangeKind::Modified),
    ];
    summary.unstaged = vec![entry_with_origin(
        "b c.txt",
        "a.txt",
        FileChangeKind::Modified,
    )];

    optimistically_unstage_paths(
        &mut summary,
        &[String::from("b c.txt"), String::from("copy.txt")],
    );

    assert_eq!(
        summary.staged,
        vec![entry("src.txt", FileChangeKind::Modified)]
    );
    assert_eq!(
        summary.unstaged,
        vec![entry("a.txt", FileChangeKind::Deleted)]
    );
    assert_eq!(
        summary.untracked,
        vec![
            entry("b c.txt", FileChangeKind::Untracked),
            entry("copy.txt", FileChangeKind::Untracked),
        ]
    );
}

#[test]
fn copy_targets_join_single_key_onto_repo_root() {
    let root = PathBuf::from("/repo");
    let keys = [key("src/lib.rs", ChangeBucket::Unstaged)];
    assert_eq!(
        git_key_absolute_paths(&root, &keys),
        vec![PathBuf::from("/repo/src/lib.rs")]
    );
}

#[test]
fn copy_targets_sort_and_dedup_multi_select() {
    let root = PathBuf::from("/repo");
    let selected = HashSet::from([
        key("b.rs", ChangeBucket::Untracked),
        key("a/x.rs", ChangeBucket::Staged),
        key("a/x.rs", ChangeBucket::Unstaged),
        key("c.rs", ChangeBucket::Conflicted),
    ]);
    assert_eq!(
        git_key_absolute_paths(&root, &selected),
        vec![
            PathBuf::from("/repo/a/x.rs"),
            PathBuf::from("/repo/b.rs"),
            PathBuf::from("/repo/c.rs"),
        ]
    );
}

#[test]
fn copy_targets_use_the_current_path_of_a_renamed_entry() {
    let root = PathBuf::from("/repo");
    let mut summary = empty_summary();
    summary.staged.push(StatusEntry {
        original_path: Some(String::from("old/name.rs")),
        ..entry("new/name.rs", FileChangeKind::Renamed)
    });
    let keys = ordered_git_keys(&summary);
    assert_eq!(
        git_key_absolute_paths(&root, &keys),
        vec![PathBuf::from("/repo/new/name.rs")]
    );
}
