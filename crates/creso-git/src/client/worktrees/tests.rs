use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::tempdir;

use crate::GitRepo;

fn git(dir: &Path, args: &[&str]) -> Result<String, Box<dyn Error>> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output()?;
    if !out.status.success() {
        return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&out.stderr)).into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Number of worktrees Git knows for the repository at `dir`, including the main checkout.
fn worktree_count(dir: &Path) -> Result<usize, Box<dyn Error>> {
    let list = git(dir, &["worktree", "list", "--porcelain"])?;
    Ok(list
        .lines()
        .filter(|line| line.starts_with("worktree "))
        .count())
}

fn identity(dir: &Path) -> Result<(), Box<dyn Error>> {
    git(dir, &["config", "user.name", "Creso Test"])?;
    git(dir, &["config", "user.email", "test@cresoedit.dev"])?;
    Ok(())
}

#[test]
fn worktree_lifecycle_keeps_the_main_checkout_untouched() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let remote = temp.path().join("remote.git");
    let main = temp.path().join("main");
    let wt_path = temp.path().join("wt-1");
    git(temp.path(), &["init", "--bare", "-b", "main", "remote.git"])?;
    git(
        temp.path(),
        &["clone", "--quiet", remote.to_str().ok_or("path")?, "main"],
    )?;
    identity(&main)?;
    git(&main, &["config", "core.autocrlf", "false"])?;
    fs::write(main.join("a.txt"), "one\n")?;
    git(&main, &["add", "a.txt"])?;
    git(&main, &["commit", "-qm", "init"])?;
    git(&main, &["push", "-q", "origin", "main"])?;
    // Local edit in the user's checkout must survive.
    fs::write(main.join("a.txt"), "user edit\n")?;

    let repo = GitRepo::discover(&main)?;
    repo.fetch_branch("origin", "main")?;
    let worktree = repo.add_worktree(&wt_path, "pilot/1-test", "origin/main")?;
    assert_eq!(fs::read_to_string(wt_path.join("a.txt"))?, "one\n");
    assert_eq!(worktree_count(repo.root())?, 2);

    fs::write(wt_path.join("b.txt"), "two\n")?;
    git(&wt_path, &["add", "b.txt"])?;
    git(&wt_path, &["commit", "-qm", "feature"])?;
    let tip = git(&wt_path, &["rev-parse", "HEAD"])?;
    fs::write(wt_path.join("b.txt"), "unsaved work\n")?;
    for start in ["origin/main", "pilot/1-test"] {
        assert!(
            repo.prepare_worktree(&wt_path, "pilot/1-test", start)
                .is_err()
        );
        assert_eq!(fs::read_to_string(wt_path.join("b.txt"))?, "unsaved work\n");
    }
    assert!(
        repo.prepare_worktree(
            &temp.path().join("collision"),
            "pilot/1-test",
            "origin/main"
        )
        .is_err()
    );
    assert_eq!(worktree_count(&main)?, 2);
    assert_eq!(git(&main, &["rev-parse", "pilot/1-test"])?, tip);

    assert_eq!(worktree.commits_ahead_of("origin/main")?, 1);
    assert_eq!(repo.commits_ahead("pilot/1-test", "origin/main")?, 1);
    assert_eq!(repo.commits_ahead("origin/main", "pilot/1-test")?, 0);
    assert!(repo.commits_ahead("pilot/missing", "origin/main").is_err());
    worktree.push_head_to("origin", "main")?;
    assert_eq!(
        git(&remote, &["log", "-1", "--format=%s", "main"])?,
        "feature"
    );

    repo.remove_worktree(&wt_path)?;
    assert!(!wt_path.exists());
    assert_eq!(worktree_count(repo.root())?, 1);
    assert_eq!(fs::read_to_string(main.join("a.txt"))?, "user edit\n");
    assert_eq!(git(&main, &["branch", "--show-current"])?, "main");

    repo.prepare_worktree(&wt_path, "pilot/1-test", "pilot/1-test")?;
    assert_eq!(git(&wt_path, &["rev-parse", "HEAD"])?, tip);
    repo.remove_worktree(&wt_path)?;
    repo.prepare_worktree(&wt_path, "pilot/2-new", "main")?;
    assert_eq!(git(&wt_path, &["branch", "--show-current"])?, "pilot/2-new");
    repo.remove_worktree(&wt_path)?;

    // Re-adding resets the existing branch instead of failing.
    repo.add_worktree(&wt_path, "pilot/1-test", "main")?;
    repo.remove_worktree(&wt_path)?;
    Ok(())
}

#[test]
fn removing_a_vanished_worktree_prunes_it() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let main = temp.path().join("main");
    fs::create_dir(&main)?;
    git(&main, &["init", "-q", "-b", "main"])?;
    identity(&main)?;
    fs::write(main.join("a.txt"), "x\n")?;
    git(&main, &["add", "."])?;
    git(&main, &["commit", "-qm", "init"])?;
    let repo = GitRepo::discover(&main)?;
    let wt_path = temp.path().join("gone");
    repo.add_worktree(&wt_path, "tmp", "main")?;
    fs::remove_dir_all(&wt_path)?;
    repo.remove_worktree(&wt_path)?;
    assert_eq!(worktree_count(repo.root())?, 1);
    Ok(())
}

#[test]
fn rejects_option_like_branch_names() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    git(temp.path(), &["init", "-q", "-b", "main"])?;
    let repo = GitRepo::discover(temp.path())?;
    assert!(
        repo.add_worktree(&temp.path().join("x"), "-x", "main")
            .is_err()
    );
    assert!(repo.push_head_to("origin", "--force").is_err());
    Ok(())
}

/// A repository at `<temp>/main` with one commit.
fn committed_repo(temp: &Path) -> Result<GitRepo, Box<dyn Error>> {
    let main = temp.join("main");
    fs::create_dir(&main)?;
    git(&main, &["init", "-q", "-b", "main"])?;
    identity(&main)?;
    fs::write(main.join("a.txt"), "x\n")?;
    git(&main, &["add", "."])?;
    git(&main, &["commit", "-qm", "init"])?;
    Ok(GitRepo::discover(&main)?)
}

/// Asserts that removing `folder` fails and leaves it with exactly the file `keep.txt`.
fn assert_removal_refused(repo: &GitRepo, folder: &Path) -> Result<(), Box<dyn Error>> {
    assert!(repo.remove_worktree(folder).is_err());
    assert_eq!(fs::read_to_string(folder.join("keep.txt"))?, "mine");
    Ok(())
}

#[test]
fn a_folder_with_a_forged_marker_naming_this_repository_is_kept() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let repo = committed_repo(temp.path())?;
    let other = temp.path().join("other");
    fs::create_dir(&other)?;
    fs::write(other.join("keep.txt"), "mine")?;
    // A marker that matches this repository exactly must not make the folder deletable.
    fs::write(
        other.join(".creso-removed-worktree"),
        repo.root().to_string_lossy().as_bytes(),
    )?;
    assert_removal_refused(&repo, &other)?;
    assert!(other.join(".creso-removed-worktree").exists());
    Ok(())
}

#[test]
fn a_new_folder_at_a_former_worktree_path_is_kept() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let repo = committed_repo(temp.path())?;
    let reused = temp.path().join("reused");
    repo.add_worktree(&reused, "tmp", "main")?;
    repo.remove_worktree(&reused)?;
    assert!(!reused.exists());
    fs::create_dir(&reused)?;
    fs::write(reused.join("keep.txt"), "mine")?;
    assert_removal_refused(&repo, &reused)?;
    assert_eq!(worktree_count(repo.root())?, 1);
    Ok(())
}

#[test]
fn a_replaced_folder_behind_a_stale_registration_is_kept() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let repo = committed_repo(temp.path())?;
    let replaced = temp.path().join("replaced");
    repo.add_worktree(&replaced, "tmp", "main")?;
    // Another tool swaps the checkout for its own folder; Git still lists the old worktree.
    fs::remove_dir_all(&replaced)?;
    fs::create_dir(&replaced)?;
    fs::write(replaced.join("keep.txt"), "mine")?;
    assert_removal_refused(&repo, &replaced)?;
    Ok(())
}

#[test]
fn new_files_in_a_worktree_are_removed_only_by_git_with_the_worktree() -> Result<(), Box<dyn Error>>
{
    let temp = tempdir()?;
    let repo = committed_repo(temp.path())?;
    let wt = temp.path().join("wt");
    repo.add_worktree(&wt, "tmp", "main")?;
    fs::write(wt.join("untracked.txt"), "new")?;
    repo.remove_worktree(&wt)?;
    assert!(!wt.exists());
    assert_eq!(worktree_count(repo.root())?, 1);
    Ok(())
}

/// Only Windows keeps open files from being deleted; elsewhere a half-removed worktree reports
/// Git's own error instead of blaming another program.
#[cfg(unix)]
#[test]
fn a_partial_removal_outside_windows_reports_gits_own_error() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt as _;
    let temp = tempdir()?;
    let repo = committed_repo(temp.path())?;
    let wt = temp.path().join("wt");
    repo.add_worktree(&wt, "tmp", "main")?;
    let sealed = wt.join("sealed");
    fs::create_dir(&sealed)?;
    fs::write(sealed.join("inside.txt"), "new")?;
    fs::set_permissions(&sealed, fs::Permissions::from_mode(0o555))?;
    let removed = repo.remove_worktree(&wt);
    fs::set_permissions(&sealed, fs::Permissions::from_mode(0o755))?;
    // Root may delete anyway; then there is nothing to report.
    if let Err(err) = removed {
        assert!(!err.to_string().contains("another program"), "{err}");
    }
    Ok(())
}
