
use super::*;

#[test]
fn queues_a_stats_refresh_while_a_previous_request_is_running() {
    let mut stats = ChatFileStatsCache::default();
    assert!(stats.begin_refresh(false, 1, 0, false));
    assert!(!stats.begin_refresh(false, 2, 1, false));
    assert!(stats.refresh_pending);
}

#[test]
fn builds_summary_totals_and_display_paths() {
    let files = vec![
        PathBuf::from("Cargo.toml"),
        PathBuf::from("crates/creso-ui/src/app.rs"),
        PathBuf::from("assets/icon.png"),
    ];
    let mut stats = BTreeMap::new();
    stats.insert(
        PathBuf::from("Cargo.toml"),
        FileDiffStat {
            kind: FileChangeKind::Modified,
            additions: 4,
            deletions: 1,
            is_binary: false,
            has_unstaged: true,
            has_staged: false,
        },
    );
    stats.insert(
        PathBuf::from("crates/creso-ui/src/app.rs"),
        FileDiffStat {
            kind: FileChangeKind::Untracked,
            additions: 20,
            deletions: 0,
            is_binary: false,
            has_unstaged: false,
            has_staged: false,
        },
    );
    stats.insert(
        PathBuf::from("assets/icon.png"),
        FileDiffStat {
            kind: FileChangeKind::Added,
            additions: 0,
            deletions: 0,
            is_binary: true,
            has_unstaged: false,
            has_staged: true,
        },
    );

    let summary = build_chat_changed_files_summary(&files, &stats);
    assert_eq!(summary.total_files, 3);
    assert_eq!(summary.total_additions, 24);
    assert_eq!(summary.total_deletions, 1);
    assert!(summary.has_line_counts);
    assert_eq!(
        summary.rows.first().map(|r| r.file_name.as_str()),
        Some("Cargo.toml")
    );
    assert_eq!(
        summary.rows.first().and_then(|r| r.dir_hint.as_deref()),
        None
    );
    assert_eq!(
        summary.rows.get(1).map(|r| r.file_name.as_str()),
        Some("app.rs")
    );
    assert_eq!(
        summary.rows.get(1).and_then(|r| r.dir_hint.as_deref()),
        Some("crates/creso-ui/src")
    );
}

#[test]
fn selects_expected_diff_open_mode_and_header_pluralization() {
    assert_eq!(header_file_count_label(1), "1 file changed");
    assert_eq!(header_file_count_label(5), "5 files changed");

    let base = FileDiffStat {
        kind: FileChangeKind::Modified,
        additions: 1,
        deletions: 1,
        is_binary: false,
        has_unstaged: true,
        has_staged: true,
    };
    assert_eq!(diff_open_mode_for_stat(base), ChatDiffOpenMode::Unstaged);
    assert_eq!(
        diff_open_mode_for_stat(FileDiffStat {
            has_unstaged: false,
            ..base
        }),
        ChatDiffOpenMode::Staged
    );
    assert_eq!(
        diff_open_mode_for_stat(FileDiffStat {
            kind: FileChangeKind::Untracked,
            ..base
        }),
        ChatDiffOpenMode::Untracked
    );
    assert_eq!(
        diff_open_mode_for_stat(FileDiffStat {
            kind: FileChangeKind::Conflicted,
            ..base
        }),
        ChatDiffOpenMode::Conflict
    );
}

#[test]
fn fingerprint_changes_when_file_list_changes() {
    let a = chat_edited_files_fingerprint(&[PathBuf::from("a.rs")]);
    let b = chat_edited_files_fingerprint(&[PathBuf::from("a.rs"), PathBuf::from("b.rs")]);
    assert_ne!(a, b);
}
