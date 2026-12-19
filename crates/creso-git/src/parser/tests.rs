use std::path::PathBuf;

use super::{
    build_untracked_unified_patch, compute_gutter_marks, parse_log_graph, parse_porcelain_v2_z,
};
use crate::{FileChangeKind, GutterChangeKind, StatusEntry};

#[test]
fn parses_branch_ahead_behind_and_all_change_buckets() {
    let raw = concat!(
        "# branch.oid abcdef1234567\0",
        "# branch.head main\0",
        "# branch.upstream origin/main\0",
        "# branch.ab +2 -1\0",
        "1 M. N... 100644 100644 100644 aaa bbb src/staged.rs\0",
        "1 .M N... 100644 100644 100644 aaa bbb src/unstaged.rs\0",
        "1 MM N... 100644 100644 100644 aaa bbb src/both.rs\0",
        "2 R. N... 100644 100644 100644 aaa bbb R100 src/new_name.rs\0src/old_name.rs\0",
        "? src/untracked.php\0",
    );

    let summary = parse_porcelain_v2_z(PathBuf::from("/repo"), raw.as_bytes());
    assert_eq!(summary.branch, "main");
    assert!(!summary.detached);
    assert_eq!(summary.upstream.as_deref(), Some("origin/main"));
    assert_eq!(summary.ahead, 2);
    assert_eq!(summary.behind, 1);

    assert_eq!(summary.staged.len(), 3);
    assert_eq!(summary.unstaged.len(), 2);
    assert_eq!(summary.untracked.len(), 1);
    assert_eq!(
        summary
            .staged
            .iter()
            .find(|e| e.path == "src/new_name.rs")
            .and_then(|e| e.original_path.as_deref()),
        Some("src/old_name.rs")
    );
    assert_eq!(
        summary.untracked.first().map(|e| e.kind),
        Some(FileChangeKind::Untracked)
    );
    assert!(summary.staged.iter().all(|entry| !entry.is_submodule));
}

#[test]
fn detects_submodule_entries_from_porcelain_sub_field() {
    let raw = concat!(
        "# branch.oid abcdef1234567\0",
        "# branch.head main\0",
        "1 M. N... 100644 100644 100644 aaa bbb src/app.rs\0",
        "1 .M SC.. 160000 160000 160000 aaa bbb vendor/lib\0",
        "1 MM S.M. 160000 160000 160000 aaa bbb deps/tool\0",
    );

    let summary = parse_porcelain_v2_z(PathBuf::from("/repo"), raw.as_bytes());
    assert_eq!(
        summary
            .staged
            .iter()
            .find(|entry| entry.path == "src/app.rs")
            .map(|entry| entry.is_submodule),
        Some(false)
    );
    assert_eq!(
        summary
            .unstaged
            .iter()
            .find(|entry| entry.path == "vendor/lib")
            .map(|entry| entry.is_submodule),
        Some(true)
    );
    assert_eq!(
        summary
            .staged
            .iter()
            .find(|entry| entry.path == "deps/tool")
            .map(|entry| entry.is_submodule),
        Some(true)
    );
    assert_eq!(
        summary
            .unstaged
            .iter()
            .find(|entry| entry.path == "deps/tool")
            .map(|entry| entry.is_submodule),
        Some(true)
    );
}

#[test]
fn computes_added_modified_and_deleted_gutter_marks() {
    let base = "line1\nline2\nline3\nline4\n";
    let current = "line1\nline2_edited\nline4\nline5_added\n";
    let marks = compute_gutter_marks(base, current);

    assert!(marks.iter().any(|m| m.kind == GutterChangeKind::Modified));
    assert!(marks.iter().any(|m| m.kind == GutterChangeKind::Added));
}

#[test]
fn pure_deletion_produces_empty_boundary_mark() {
    let base = "a\nb\nc\n";
    let current = "a\nc\n";
    let marks = compute_gutter_marks(base, current);
    assert_eq!(marks.len(), 1);
    let first = marks.first();
    assert_eq!(first.map(|m| m.kind), Some(GutterChangeKind::Deleted));
    assert_eq!(first.map(|m| m.byte_range.is_empty()), Some(true));
}

#[test]
fn untracked_patch_contains_standard_unified_headers() {
    let patch = build_untracked_unified_patch("hello.php", "<?php\necho 1;\n");
    assert!(patch.contains("--- /dev/null"));
    assert!(patch.contains("+++ b/hello.php"));
    assert!(patch.contains("+<?php\n"));
}

#[test]
fn parses_log_graph_records_and_ignores_pure_graph_lines() -> Result<(), String> {
    let raw = concat!(
        "* \u{1e}aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\u{1f}AAAAAAA\u{1f}",
        "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\u{1f}HEAD -> main, tag: v1\u{1f}",
        "fix: thing\u{1f}Ada\u{1f}1700000000\n",
        "|\\  \n",
        "| * \u{1e}bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\u{1f}BBBBBBB\u{1f}\u{1f}",
        "origin/main\u{1f}feature tip\u{1f}Bob\u{1f}1699999999\n",
    );
    let nodes = parse_log_graph(raw.as_bytes());
    assert_eq!(nodes.len(), 2);
    let first = nodes.first().ok_or("missing first node")?;
    assert_eq!(first.short_hash, "AAAAAAA");
    assert_eq!(first.subject, "fix: thing");
    assert_eq!(first.author, "Ada");
    assert_eq!(first.timestamp, 1_700_000_000);
    assert_eq!(first.refs.len(), 2);
    assert_eq!(first.parents.len(), 1);
    assert!(first.graph.contains('*'));
    let second = nodes.get(1).ok_or("missing second node")?;
    assert_eq!(second.parents, [] as [String; 0]);
    assert_eq!(second.refs, vec![String::from("origin/main")]);
    Ok(())
}

#[test]
fn compute_gutter_marks_short_circuits_identical_text() {
    let text = "line 1\nline 2\nline 3\n".repeat(200);
    assert_eq!(compute_gutter_marks(&text, &text), Vec::new());
}

#[test]
fn parses_staged_rename_with_spaces_and_keeps_copy_distinct() {
    let raw = concat!(
        "# branch.oid abcdef1234567\0",
        "# branch.head main\0",
        "2 R. N... 100644 100644 100644 aaa bbb R100 b c.txt\0a.txt\0",
        "2 RM N... 100644 100644 100644 aaa bbb R100 dir/new file.txt\0dir/old file.txt\0",
        "2 C. N... 100644 100644 100644 aaa bbb C100 copy of a.txt\0a.txt\0",
        "1 M. N... 100644 100644 100644 aaa bbb a.txt\0",
    );

    let summary = parse_porcelain_v2_z(PathBuf::from("/repo"), raw.as_bytes());
    let rename = summary.staged.iter().find(|entry| entry.path == "b c.txt");
    assert_eq!(
        rename.map(|entry| entry.kind),
        Some(FileChangeKind::Renamed)
    );
    assert_eq!(
        rename.and_then(|entry| entry.original_path.as_deref()),
        Some("a.txt")
    );
    assert_eq!(
        rename.and_then(StatusEntry::unstage_original_path),
        Some("a.txt")
    );

    let rename_with_edit = summary
        .unstaged
        .iter()
        .find(|entry| entry.path == "dir/new file.txt");
    assert_eq!(
        rename_with_edit.map(|entry| entry.kind),
        Some(FileChangeKind::Modified)
    );
    assert_eq!(
        rename_with_edit.and_then(StatusEntry::unstage_original_path),
        None
    );

    let copy = summary
        .staged
        .iter()
        .find(|entry| entry.path == "copy of a.txt");
    assert_eq!(copy.map(|entry| entry.kind), Some(FileChangeKind::Copied));
    assert_eq!(
        copy.and_then(|entry| entry.original_path.as_deref()),
        Some("a.txt")
    );
    assert_eq!(copy.and_then(StatusEntry::unstage_original_path), None);

    assert_eq!(
        summary.unstage_paths_for(&["b c.txt"]),
        ["b c.txt", "a.txt"]
    );
    assert_eq!(
        summary.unstage_paths_for(&["copy of a.txt"]),
        ["copy of a.txt"]
    );
    assert_eq!(
        summary.unstage_paths_for(&["b c.txt", "copy of a.txt"]),
        ["b c.txt", "a.txt", "copy of a.txt"]
    );
}

#[test]
fn marks_unborn_head_from_initial_branch_oid() {
    let unborn = parse_porcelain_v2_z(
        PathBuf::from("/repo"),
        b"# branch.oid (initial)\0# branch.head main\0",
    );
    assert!(unborn.unborn);
    assert_eq!(unborn.branch, "main");
    let born = parse_porcelain_v2_z(
        PathBuf::from("/repo"),
        b"# branch.oid abcdef1234567\0# branch.head main\0",
    );
    assert!(!born.unborn);
}
