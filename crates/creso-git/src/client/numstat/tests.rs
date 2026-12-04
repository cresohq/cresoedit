
use std::fs;
use std::process::Command;

use super::*;

fn git(dir: &Path, args: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output()?;
    if !out.status.success() {
        return Err(format!(
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        )
        .into());
    }
    Ok(())
}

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
