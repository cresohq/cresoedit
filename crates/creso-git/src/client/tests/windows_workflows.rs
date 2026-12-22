//! Windows Git workflows in Unicode paths with spaces: linked worktrees, a local bare remote,
//! conflicts, and files another program holds open.

use std::error::Error;
use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::Path;

use super::{GitRepo, commit, run_setup_git, tempdir};
use crate::PullOptions;

/// A repository at `root` on `main` with one committed file, fixed line endings and identity.
fn repo_with_file(root: &Path, name: &str, text: &str) -> Result<GitRepo, Box<dyn Error>> {
    fs::create_dir_all(root)?;
    run_setup_git(root, &["init", "-q", "-b", "main"])?;
    run_setup_git(root, &["config", "core.autocrlf", "false"])?;
    let repo = GitRepo::discover(root)?;
    repo.set_local_identity("Creso Test", "test@example.invalid")?;
    fs::write(root.join(name), text)?;
    repo.stage_file(name)?;
    commit(&repo, "base")?;
    Ok(repo)
}

/// Opens `path` so no other handle may write or delete it, like an editor that locks its file.
fn hold(path: &Path) -> std::io::Result<File> {
    OpenOptions::new().read(true).share_mode(0x1).open(path)
}

#[test]
fn linked_worktrees_in_unicode_folders_commit_and_go_away() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let repo = repo_with_file(&dir.path().join("Projekt Ü"), "datei ä.txt", "eins\n")?;
    let wt_path = dir.path().join("Arbeits Baum 日本");
    let wt = repo.add_worktree(&wt_path, "feature/ü-test", "main")?;
    assert_eq!(wt.root(), wt_path.canonicalize()?);
    assert_eq!(wt.status()?.branch, "feature/ü-test");
    fs::write(wt_path.join("datei ä.txt"), "eins\nzwei\n")?;
    assert_eq!(
        wt.status()?.unstaged.first().map(|e| e.path.as_str()),
        Some("datei ä.txt")
    );
    wt.stage_file("datei ä.txt")?;
    commit(&wt, "im Baum")?;
    assert_eq!(repo.commits_ahead("feature/ü-test", "main")?, 1);
    // The user's checkout is untouched.
    assert_eq!(
        fs::read_to_string(repo.root().join("datei ä.txt"))?,
        "eins\n"
    );
    repo.remove_worktree(&wt_path)?;
    assert!(!wt_path.exists());

    let second = dir.path().join("zweiter Baum ö");
    repo.prepare_worktree(&second, "feature/ü-test", "feature/ü-test")?;
    assert_eq!(
        GitRepo::discover(&second)?.status()?.branch,
        "feature/ü-test"
    );
    repo.remove_clean_worktree(&second)?;
    assert!(!second.exists());
    Ok(())
}

#[test]
fn a_held_file_leaves_the_worktree_folder_with_an_explicit_error() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let repo = repo_with_file(&dir.path().join("Projekt Ü"), "a.txt", "a\n")?;
    let wt_path = dir.path().join("Baum mit Sperre");
    repo.add_worktree(&wt_path, "gesperrt", "main")?;
    let held = hold(&wt_path.join("a.txt"))?;
    let first = repo.remove_worktree(&wt_path);
    drop(held);
    let message = first
        .err()
        .ok_or("removal ignored the held file")?
        .to_string();
    assert!(message.contains("only in part"), "{message}");
    assert!(message.contains("Baum mit Sperre"), "{message}");
    assert!(!message.contains(r"\\?\"), "{message}");
    // Git kept the held file; CresoEdit deletes nothing on its own, also on a retry.
    assert_eq!(fs::read_to_string(wt_path.join("a.txt"))?, "a\n");
    fs::write(wt_path.join("neu.txt"), "new")?;
    assert!(repo.remove_worktree(&wt_path).is_err());
    assert_eq!(fs::read_to_string(wt_path.join("a.txt"))?, "a\n");
    assert_eq!(fs::read_to_string(wt_path.join("neu.txt"))?, "new");
    let listed = String::from_utf8(
        std::process::Command::new("git")
            .arg("-C")
            .arg(repo.root())
            .args(["worktree", "list", "--porcelain"])
            .output()?
            .stdout,
    )?;
    assert_eq!(listed.matches("worktree ").count(), 1, "{listed}");
    Ok(())
}

#[test]
fn push_and_pull_through_a_local_bare_remote_with_unicode_paths() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let bare = dir.path().join("Ferne Ablage ü.git");
    fs::create_dir(&bare)?;
    run_setup_git(&bare, &["init", "-q", "--bare", "-b", "main"])?;
    let first = repo_with_file(&dir.path().join("Erster Klon"), "notiz.txt", "a\r\n")?;
    run_setup_git(
        first.root(),
        &["remote", "add", "origin", &bare.to_string_lossy()],
    )?;
    first.publish(Some("origin"))?;

    let second_path = dir.path().join("Zweiter Klon 日本");
    let cloned = std::process::Command::new("git")
        .args(["clone", "-q", "-c", "core.autocrlf=false"])
        .arg(&bare)
        .arg(&second_path)
        .status()?;
    assert!(cloned.success());
    let second = GitRepo::discover(&second_path)?;
    second.set_local_identity("Creso Test", "test@example.invalid")?;
    fs::write(second_path.join("notiz.txt"), "a\r\nb\r\n")?;
    second.stage_file("notiz.txt")?;
    commit(&second, "zweite Zeile")?;
    second.push()?;

    first.pull_with_options(&PullOptions::default())?;
    assert_eq!(fs::read(first.root().join("notiz.txt"))?, b"a\r\nb\r\n");
    assert_eq!(first.commits_ahead_of("origin/main")?, 0);
    Ok(())
}

#[test]
fn a_conflict_is_listed_resolved_and_aborted() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let repo = repo_with_file(&dir.path().join("Konflikt Ü"), "geteilt ä.txt", "basis\r\n")?;
    run_setup_git(repo.root(), &["switch", "-q", "-c", "andere"])?;
    fs::write(repo.root().join("geteilt ä.txt"), "andere\r\n")?;
    repo.stage_file("geteilt ä.txt")?;
    commit(&repo, "andere")?;
    run_setup_git(repo.root(), &["switch", "-q", "main"])?;
    fs::write(repo.root().join("geteilt ä.txt"), "haupt\r\n")?;
    repo.stage_file("geteilt ä.txt")?;
    commit(&repo, "haupt")?;

    assert!(repo.merge_branch("andere").is_err());
    let conflicted = repo.status()?.conflicted;
    assert_eq!(
        conflicted.first().map(|e| e.path.as_str()),
        Some("geteilt ä.txt")
    );
    repo.abort_merge()?;
    assert_eq!(repo.status()?.conflicted, []);
    assert_eq!(fs::read(repo.root().join("geteilt ä.txt"))?, b"haupt\r\n");

    assert!(repo.merge_branch("andere").is_err());
    repo.checkout_theirs("geteilt ä.txt")?;
    assert_eq!(repo.status()?.conflicted, []);
    assert_eq!(fs::read(repo.root().join("geteilt ä.txt"))?, b"andere\r\n");
    commit(&repo, "gelöst")?;
    Ok(())
}

#[test]
fn a_merge_that_must_rewrite_a_held_file_fails_and_can_be_retried() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let repo = repo_with_file(&dir.path().join("Gesperrt Ü"), "offen.txt", "eins\n")?;
    run_setup_git(repo.root(), &["switch", "-q", "-c", "neu"])?;
    fs::write(repo.root().join("offen.txt"), "zwei\n")?;
    repo.stage_file("offen.txt")?;
    commit(&repo, "neu")?;
    run_setup_git(repo.root(), &["switch", "-q", "main"])?;

    let held = hold(&repo.root().join("offen.txt"))?;
    let result = repo.merge_branch("neu");
    drop(held);
    assert!(result.is_err(), "the merge rewrote a held file");
    assert_eq!(fs::read_to_string(repo.root().join("offen.txt"))?, "eins\n");
    repo.merge_branch("neu")?;
    assert_eq!(fs::read_to_string(repo.root().join("offen.txt"))?, "zwei\n");
    assert_eq!(repo.status()?.unstaged, []);
    Ok(())
}
