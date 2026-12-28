use std::fs;

use super::super::test_support::git;
use super::*;

#[test]
fn parses_numstat_z_records_including_binary_and_spaces() {
    let raw = b"12\t3\tsrc/my file.rs\x00-\t-\tassets/logo.png\x000\t5\told.txt\x00";
    let parsed = parse_numstat_z(raw);
    assert_eq!(parsed.get("src/my file.rs"), Some(&(12, 3, false)));
    assert_eq!(parsed.get("assets/logo.png"), Some(&(0, 0, true)));
    assert_eq!(parsed.get("old.txt"), Some(&(0, 5, false)));
}

#[test]
fn counts_text_lines_matching_git_numstat() {
    assert_eq!(count_text_lines(b""), 0);
    assert_eq!(count_text_lines(b"one"), 1);
    assert_eq!(count_text_lines(b"one\n"), 1);
    assert_eq!(count_text_lines(b"one\ntwo"), 2);
    assert_eq!(count_text_lines(b"one\ntwo\n"), 2);
}

#[test]
fn computes_diff_stats_for_modified_staged_untracked_and_clean_files()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    git(root, &["init", "-b", "main"])?;
    git(root, &["config", "user.name", "Test"])?;
    git(root, &["config", "user.email", "test@example.com"])?;

    fs::write(root.join("clean.rs"), "fn clean() {}\n")?;
    fs::write(root.join("modified.rs"), "line1\nline2\nline3\n")?;
    fs::write(root.join("staged.rs"), "old\n")?;
    git(root, &["add", "."])?;
    git(root, &["commit", "-m", "init"])?;

    fs::write(root.join("modified.rs"), "line1\nchanged\nline3\nadded\n")?;
    fs::write(root.join("staged.rs"), "new1\nnew2\n")?;
    git(root, &["add", "staged.rs"])?;
    fs::write(root.join("untracked.rs"), "a\nb\nc\n")?;
    fs::write(root.join("bin.dat"), b"\x00\x01\x02")?;

    let repo = GitRepo::discover(root)?;
    let stats = repo.path_diff_stats(&[
        String::from("clean.rs"),
        String::from("modified.rs"),
        String::from("staged.rs"),
        String::from("untracked.rs"),
        String::from("bin.dat"),
        String::from("../escape.rs"),
    ])?;

    assert!(!stats.contains_key("clean.rs"));
    assert!(!stats.contains_key("../escape.rs"));
    assert_eq!(
        stats.get("modified.rs"),
        Some(&FileDiffStat {
            kind: FileChangeKind::Modified,
            additions: 2,
            deletions: 1,
            is_binary: false,
            has_unstaged: true,
            has_staged: false,
        })
    );
    assert_eq!(
        stats.get("staged.rs"),
        Some(&FileDiffStat {
            kind: FileChangeKind::Modified,
            additions: 2,
            deletions: 1,
            is_binary: false,
            has_unstaged: false,
            has_staged: true,
        })
    );
    assert_eq!(
        stats.get("untracked.rs"),
        Some(&FileDiffStat {
            kind: FileChangeKind::Untracked,
            additions: 3,
            deletions: 0,
            is_binary: false,
            has_unstaged: false,
            has_staged: false,
        })
    );
    assert_eq!(
        stats.get("bin.dat"),
        Some(&FileDiffStat {
            kind: FileChangeKind::Untracked,
            additions: 0,
            deletions: 0,
            is_binary: true,
            has_unstaged: false,
            has_staged: false,
        })
    );
    Ok(())
}

#[test]
fn before_the_first_commit_staged_and_later_edits_are_added_up()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    git(root, &["init", "-b", "main"])?;
    fs::write(root.join("new.rs"), "one\ntwo\n")?;
    git(root, &["add", "new.rs"])?;
    fs::write(root.join("new.rs"), "one\nchanged\nadded\n")?;

    let stats = GitRepo::discover(root)?.path_diff_stats(&[String::from("new.rs")])?;
    assert_eq!(
        stats.get("new.rs"),
        Some(&FileDiffStat {
            kind: FileChangeKind::Added,
            additions: 4,
            deletions: 1,
            is_binary: false,
            has_unstaged: true,
            has_staged: true,
        })
    );
    Ok(())
}

/// Counts of zero would look like a change without any lines.
#[test]
fn a_failing_diff_is_reported() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    git(root, &["init", "-b", "main"])?;
    fs::write(root.join("a.rs"), "one\n")?;
    git(root, &["add", "a.rs"])?;
    fs::write(root.join("a.rs"), "one\ntwo\n")?;
    // Without the staged content `git status` still works, but `git diff` cannot count lines.
    let objects = root.join(".git/objects");
    fs::remove_dir_all(&objects)?;
    fs::create_dir(&objects)?;

    let repo = GitRepo::discover(root)?;
    assert_eq!(repo.status()?.staged.len(), 1);
    let stats = repo.path_diff_stats(&[String::from("a.rs")]);
    assert!(stats.is_err(), "{stats:?}");
    Ok(())
}
