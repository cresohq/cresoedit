//! Tests for diff encoding, truncation, and hunk staging.

use std::error::Error;
use std::fs;
use std::process::Command;

use tempfile::tempdir;

use super::truncate_commit_diff;
use crate::{GitRepo, HunkApplyMode};

#[test]
fn truncates_multibyte_diff_at_the_last_boundary_within_the_limit() -> Result<(), &'static str> {
    let diff = "+Grüße aus München 📝\n".repeat(16);
    for limit in 256..300 {
        let mut truncated = diff.clone();
        truncate_commit_diff(&mut truncated, limit);
        let prefix = truncated
            .strip_suffix("\n…(truncated)…\n")
            .ok_or("expected truncation marker")?;
        assert!(diff.starts_with(prefix));
        assert!(prefix.len() <= limit);
        let next = diff
            .get(prefix.len()..)
            .and_then(|rest| rest.chars().next())
            .ok_or("expected more diff text")?;
        assert!(prefix.len() + next.len_utf8() > limit);
    }
    Ok(())
}

fn git(dir: &std::path::Path, args: &[&str]) -> Result<Vec<u8>, Box<dyn Error>> {
    let output = Command::new("git").arg("-C").arg(dir).args(args).output()?;
    if !output.status.success() {
        return Err(format!("git {args:?} failed").into());
    }
    Ok(output.stdout)
}

fn latin1_decode(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| char::from(byte)).collect()
}

fn latin1_encode(text: &str) -> std::io::Result<Vec<u8>> {
    text.chars()
        .map(|ch| u8::try_from(ch).map_err(std::io::Error::other))
        .collect()
}

#[test]
fn latin1_hunks_show_their_characters_and_stage_their_bytes() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    git(root, &["init", "-b", "main"])?;
    git(root, &["config", "user.name", "Creso Test"])?;
    git(root, &["config", "user.email", "test@cresoedit.dev"])?;
    let repo = GitRepo::discover(root)?;
    let file = root.join("menu.txt");
    let mut baseline = b"caf\xE9\n".to_vec();
    for line in 2..=20 {
        baseline.extend(format!("line{line}\n").into_bytes());
    }
    fs::write(&file, &baseline)?;
    repo.stage_file("menu.txt")?;
    repo.commit("baseline")?;

    let mut edited = baseline.clone();
    edited.splice(..4, b"cr\xE8me".iter().copied());
    edited.extend(b"na\xEFve\n");
    fs::write(&file, &edited)?;

    assert_eq!(repo.head_file_bytes("menu.txt")?, Some(baseline));
    let patch = repo.diff_file_with("menu.txt", false, false, latin1_decode)?;
    assert!(patch.contains("+crème"), "{patch}");
    assert!(patch.contains("-café"), "{patch}");
    let hunks = GitRepo::parse_diff_hunks(&patch);
    let first = hunks.first().ok_or("expected a hunk")?;
    repo.apply_hunk_encoded("menu.txt", first, HunkApplyMode::Stage, latin1_encode)?;
    let staged = git(root, &["diff", "--cached", "--no-color"])?;
    assert!(staged.windows(7).any(|w| w == b"+cr\xE8me\n"));
    assert!(!staged.windows(6).any(|w| w == b"na\xEFve"));

    let untracked = root.join("new.txt");
    fs::write(&untracked, b"\xE9t\xE9\n")?;
    let patch = repo.diff_file_with("new.txt", false, true, latin1_decode)?;
    assert!(patch.contains("+été"), "{patch}");
    Ok(())
}
