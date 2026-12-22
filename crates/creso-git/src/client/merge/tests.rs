use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::{TempDir, tempdir};

use super::unmerged_stages;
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

#[test]
fn stages_are_read_for_exactly_one_path() {
    let listed =
        b"100644 aa 1\tdir/a.txt\x00100644 bb 3\tdir/a.txt\x00100644 cc 2\tdir/a.txt/b\x00";
    assert_eq!(unmerged_stages(listed, "dir/a.txt"), [b"1", b"3"]);
    let none: [&[u8]; 0] = [];
    assert_eq!(unmerged_stages(listed, "dir"), none);
    assert_eq!(unmerged_stages(b"", "dir/a.txt"), none);
}
