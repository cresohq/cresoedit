use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::tempdir;

use super::{global_identity_with_file, without_conflict_list};
use crate::GitError;
use crate::client::GitRepo;
use crate::client::test_support::commit;

fn git(dir: &Path, args: &[&str]) -> Result<(), Box<dyn Error>> {
    let status = Command::new("git").arg("-C").arg(dir).args(args).status()?;
    if !status.success() {
        return Err(format!("git {args:?} failed").into());
    }
    Ok(())
}

/// A repository with an identity and one file committed per entry of `files`.
fn repo_with_commits(root: &Path, files: &[&str]) -> Result<GitRepo, Box<dyn Error>> {
    git(root, &["init", "-b", "main"])?;
    let repo = GitRepo::discover(root)?;
    repo.set_local_identity("Creso Test", "test@cresoedit.dev")?;
    for name in files {
        fs::write(root.join(name), name)?;
        repo.stage_file(name)?;
        commit(&repo, &format!("Add {name}"))?;
    }
    Ok(repo)
}

#[test]
fn undoes_a_pushed_commit_only_when_allowed() -> Result<(), Box<dyn Error>> {
    let local = tempdir()?;
    let remote = tempdir()?;
    git(remote.path(), &["init", "--bare", "-b", "main"])?;
    let repo = repo_with_commits(local.path(), &["base.txt", "pushed.txt"])?;
    let remote_path = remote.path().to_str().ok_or("remote path is not UTF-8")?;
    git(local.path(), &["remote", "add", "origin", remote_path])?;
    repo.publish(None)?;
    assert!(repo.status()?.head_is_pushed());

    assert!(matches!(
        repo.undo_last_commit(false),
        Err(GitError::CommitAlreadyPushed)
    ));
    assert_eq!(repo.head_commit_message()?, "Add pushed.txt");

    assert_eq!(repo.undo_last_commit(true)?, "Add pushed.txt");
    let status = repo.status()?;
    assert_eq!((status.ahead, status.behind), (0, 1));
    let staged: Vec<&str> = status.staged.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(staged, ["pushed.txt"]);
    assert_eq!(repo.head_commit_message()?, "Add base.txt");
    Ok(())
}

#[test]
fn refuses_to_undo_the_root_commit_with_a_clear_error() -> Result<(), Box<dyn Error>> {
    let local = tempdir()?;
    let repo = repo_with_commits(local.path(), &["only.txt"])?;
    let err = repo
        .undo_last_commit(false)
        .err()
        .ok_or("undo of the root commit must fail")?;
    assert!(matches!(err, GitError::CannotUndoRootCommit));
    assert!(err.to_string().contains("first commit"));
    assert_eq!(repo.head_commit_message()?, "Add only.txt");
    Ok(())
}

#[test]
fn reports_nothing_to_undo_and_unborn_head_without_commits() -> Result<(), Box<dyn Error>> {
    let local = tempdir()?;
    let repo = repo_with_commits(local.path(), &[])?;
    assert!(repo.status()?.unborn);
    assert!(matches!(
        repo.undo_last_commit(true),
        Err(GitError::NothingToUndo)
    ));
    fs::write(local.path().join("a.txt"), "a")?;
    repo.stage_file("a.txt")?;
    commit(&repo, "First")?;
    assert!(!repo.status()?.unborn);
    Ok(())
}

#[test]
fn reads_global_identity_from_config_file() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let cfg = dir.path().join("gitconfig");
    fs::write(
        &cfg,
        "[user]\n\tname = Ada Lovelace\n\temail = ada@example.com\n",
    )?;
    let identity = global_identity_with_file(Some(&cfg))?;
    assert_eq!(identity.name, "Ada Lovelace");
    assert_eq!(identity.email, "ada@example.com");
    assert!(identity.is_complete());
    Ok(())
}

#[test]
fn missing_keys_yield_empty_identity() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let cfg = dir.path().join("empty.gitconfig");
    fs::write(&cfg, "")?;
    let identity = global_identity_with_file(Some(&cfg))?;
    assert_eq!(identity.name, "");
    assert_eq!(identity.email, "");
    assert!(!identity.is_complete());
    Ok(())
}

#[test]
fn only_the_conflict_list_at_the_end_is_cut() {
    let cut = |message: &str| {
        without_conflict_list(message.as_bytes())
            .map(|text| String::from_utf8_lossy(text).into_owned())
    };
    for (message, expected) in [
        (
            "Merge\n\n# Conflicts:\n#\ta b.txt\n#\tc.txt\n",
            Some("Merge"),
        ),
        ("Merge\n\n; Conflicts:\n;\ta.txt\n", Some("Merge")),
        ("#1\n\n# note\n\n# Conflicts:\n#\ta\n", Some("#1\n\n# note")),
        (
            "Merge\n\n# ------------------------ >8 ------------------------\n\
             # Do not modify or remove the line above.\n#\n# Conflicts:\n#\ta\n",
            Some("Merge"),
        ),
        ("# Conflicts:\n#\ta\n", Some("")),
        ("Merge\n", None),
        ("Merge\n\n# Conflicts:\n", None),
        ("Merge\n\n# Conflicts:\n#\ta\n\nSigned-off-by: x\n", None),
        ("#\ta\n", None),
        ("", None),
    ] {
        assert_eq!(cut(message).as_deref(), expected, "{message:?}");
    }
}
