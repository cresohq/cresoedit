use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::{TempDir, tempdir};

use super::{resolved_mode, unmerged_stages};
use crate::client::GitRepo;
use crate::client::test_support::commit;

fn git(dir: &Path, args: &[&str]) -> Result<bool, Box<dyn Error>> {
    let output = Command::new("git").arg("-C").arg(dir).args(args).output()?;
    Ok(output.status.success())
}

/// A merge of `side` into `main` that stopped with three conflicts: `both.txt` changed on both
/// sides, `we-deleted.txt` deleted here, and `they-deleted.txt` deleted there.
fn conflicted_merge() -> Result<(TempDir, GitRepo), Box<dyn Error>> {
    conflicted_merge_with(&[])
}

/// [`conflicted_merge`] with extra arguments for `git merge`.
fn conflicted_merge_with(args: &[&str]) -> Result<(TempDir, GitRepo), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path();
    git(root, &["init", "-b", "main"])?;
    git(root, &["config", "core.autocrlf", "false"])?;
    let repo = GitRepo::discover(root)?;
    repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    let write = |name: &str, text: &str| fs::write(root.join(name), text);
    for name in ["both.txt", "we-deleted.txt", "they-deleted.txt"] {
        write(name, "base\n")?;
    }
    repo.stage_all()?;
    commit(&repo, "base")?;

    git(root, &["switch", "-c", "side"])?;
    write("both.txt", "theirs\n")?;
    write("we-deleted.txt", "theirs\n")?;
    fs::remove_file(root.join("they-deleted.txt"))?;
    repo.stage_all()?;
    commit(&repo, "side")?;

    git(root, &["switch", "main"])?;
    write("both.txt", "ours\n")?;
    write("they-deleted.txt", "ours\n")?;
    fs::remove_file(root.join("we-deleted.txt"))?;
    repo.stage_all()?;
    commit(&repo, "main")?;

    if git(root, &[&["merge", "side"], args].concat())? {
        return Err("expected merge conflicts".into());
    }
    assert_eq!(repo.status()?.conflicted.len(), 3);
    Ok((temp, repo))
}

const FILES: [&str; 3] = ["both.txt", "we-deleted.txt", "they-deleted.txt"];

fn contents(root: &Path) -> [Option<String>; 3] {
    FILES.map(|name| fs::read_to_string(root.join(name)).ok())
}

#[test]
fn ours_keeps_our_deletions_and_our_text() -> Result<(), Box<dyn Error>> {
    let (temp, repo) = conflicted_merge()?;
    for path in FILES {
        repo.checkout_ours(path)?;
    }
    assert_eq!(repo.status()?.conflicted.len(), 0);
    let ours = Some(String::from("ours\n"));
    assert_eq!(contents(temp.path()), [ours.clone(), None, ours]);
    Ok(())
}

#[test]
fn theirs_keeps_their_deletions_and_their_text() -> Result<(), Box<dyn Error>> {
    let (temp, repo) = conflicted_merge()?;
    for path in FILES {
        repo.checkout_theirs(path)?;
    }
    assert_eq!(repo.status()?.conflicted.len(), 0);
    let theirs = Some(String::from("theirs\n"));
    assert_eq!(contents(temp.path()), [theirs.clone(), theirs, None]);
    Ok(())
}

#[test]
fn a_file_without_a_conflict_is_never_removed() -> Result<(), Box<dyn Error>> {
    let (temp, repo) = conflicted_merge()?;
    repo.checkout_ours("both.txt")?;
    // A second click on a list that was not refreshed yet.
    repo.checkout_theirs("both.txt")?;
    assert_eq!(contents(temp.path())[0].as_deref(), Some("ours\n"));
    Ok(())
}

#[test]
fn continued_merge_leaves_git_comments_out_of_the_message() -> Result<(), Box<dyn Error>> {
    let (_temp, repo) = conflicted_merge()?;
    for path in FILES {
        repo.checkout_ours(path)?;
    }
    repo.continue_merge()?;
    assert_eq!(repo.head_commit_message()?, "Merge branch 'side'");
    Ok(())
}

#[test]
fn continued_merge_keeps_message_lines_that_start_like_comments() -> Result<(), Box<dyn Error>> {
    let (temp, repo) = conflicted_merge_with(&["-m", "#42 Merge the parser"])?;
    for path in FILES {
        repo.checkout_ours(path)?;
    }
    repo.continue_merge()?;
    assert_eq!(repo.head_commit_message()?, "#42 Merge the parser");
    // Still a merge of both sides.
    assert!(git(temp.path(), &["rev-parse", "--verify", "HEAD^2"])?);
    Ok(())
}

fn staged(root: &Path, spec: &str) -> Result<String, Box<dyn Error>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["show", spec])
        .output()?;
    Ok(String::from_utf8(output.stdout)?)
}

#[test]
fn staging_a_resolution_takes_the_given_content() -> Result<(), Box<dyn Error>> {
    let (temp, repo) = conflicted_merge()?;
    let on_disk = contents(temp.path());
    repo.stage_resolved("both.txt", b"ours\r\ntheirs")?;
    assert_eq!(staged(temp.path(), ":both.txt")?, "ours\r\ntheirs");
    // Neither the file nor the other conflicts change.
    assert_eq!(contents(temp.path()), on_disk);
    let conflicted: Vec<String> = repo
        .status()?
        .conflicted
        .into_iter()
        .map(|entry| entry.path)
        .collect();
    assert_eq!(conflicted, ["they-deleted.txt", "we-deleted.txt"]);
    // A second save of the same file.
    repo.stage_resolved("both.txt", b"again\n")?;
    assert_eq!(staged(temp.path(), ":both.txt")?, "again\n");
    Ok(())
}

#[test]
fn staging_a_resolution_applies_the_filters_of_the_path() -> Result<(), Box<dyn Error>> {
    let (temp, repo) = conflicted_merge()?;
    fs::write(temp.path().join(".gitattributes"), "*.txt text eol=crlf\n")?;
    repo.stage_resolved("both.txt", b"ours\r\ntheirs\r\n")?;
    assert_eq!(staged(temp.path(), ":both.txt")?, "ours\ntheirs\n");
    Ok(())
}

#[test]
fn staging_a_path_git_does_not_know_fails() -> Result<(), Box<dyn Error>> {
    let (_temp, repo) = conflicted_merge()?;
    assert!(repo.stage_resolved("new.txt", b"text").is_err());
    assert!(repo.stage_resolved("../both.txt", b"text").is_err());
    Ok(())
}

#[test]
fn a_resolution_keeps_the_mode_a_side_changed() {
    let mode = |listed: &[u8]| resolved_mode(listed, "a");
    let (plain, executable) = (Some("100644".to_owned()), Some("100755".to_owned()));
    assert_eq!(
        mode(b"100644 aa 1\ta\x00100644 bb 2\ta\x00100755 cc 3\ta\x00"),
        executable
    );
    assert_eq!(
        mode(b"100644 aa 1\ta\x00100755 bb 2\ta\x00100644 cc 3\ta\x00"),
        executable
    );
    assert_eq!(
        mode(b"100755 aa 1\ta\x00100644 bb 2\ta\x00100755 cc 3\ta\x00"),
        plain
    );
    // Added on both sides, only there on theirs, and resolved before.
    assert_eq!(mode(b"100644 bb 2\ta\x00100755 cc 3\ta\x00"), plain);
    assert_eq!(mode(b"100755 cc 3\ta\x00"), executable);
    assert_eq!(mode(b"100755 cc 0\ta\x00"), executable);
    assert_eq!(mode(b"100755 cc 0\ta/b\x00"), None);
}

#[test]
fn stages_are_read_for_exactly_one_path() {
    let listed =
        b"100644 aa 1\tdir/a.txt\x00100644 bb 3\tdir/a.txt\x00100644 cc 2\tdir/a.txt/b\x00";
    assert_eq!(unmerged_stages(listed, "dir/a.txt"), [b"1", b"3"]);
    let none: [&[u8]; 0] = [];
    assert_eq!(unmerged_stages(listed, "dir"), none);
    assert_eq!(unmerged_stages(b"", "dir/a.txt"), none);
}
