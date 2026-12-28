use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::tempdir;

use super::{GitDirs, RefsFingerprint, RefsOverview};
use crate::GitRepo;

type TestResult = Result<(), Box<dyn Error>>;

fn git(dir: &Path, args: &[&str]) -> TestResult {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Creso Test", "-c", "user.email=t@creso.dev"])
        .args(args)
        .output()?;
    if !out.status.success() {
        return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&out.stderr)).into());
    }
    Ok(())
}

fn commit(dir: &Path, text: &str) -> TestResult {
    fs::write(dir.join("a.txt"), text)?;
    git(dir, &["add", "a.txt"])?;
    git(dir, &["commit", "-qm", text])
}

fn init(dir: &Path) -> TestResult {
    fs::create_dir_all(dir)?;
    git(dir, &["init", "-q", "-b", "main"])?;
    commit(dir, "one")
}

/// Whether the next overview would be answered without starting Git.
fn is_known(repo: &GitRepo) -> Result<bool, Box<dyn Error>> {
    let dirs = GitDirs::of(repo.root()).ok_or("no metadata folder")?;
    Ok(repo.refs.get(&RefsFingerprint::take(&dirs)).is_some())
}

/// Runs `change` as another program would and checks that the overview shows it.
fn assert_noticed(repo: &GitRepo, change: impl FnOnce() -> TestResult) -> TestResult {
    let before = repo.refs_overview();
    assert!(is_known(repo)?);
    change()?;
    assert!(!is_known(repo)?);
    let after = repo.refs_overview();
    assert_ne!(after, before);
    assert_eq!(
        after,
        RefsOverview {
            branches: repo.branches()?,
            history: repo.log_graph(super::HISTORY_LIMIT)?,
            stashes: repo.stash_list()?,
            problem: None,
        }
    );
    Ok(())
}

#[test]
fn saving_and_staging_files_keep_the_overview() -> TestResult {
    let temp = tempdir()?;
    init(temp.path())?;
    let repo = GitRepo::discover(temp.path())?;
    let overview = repo.refs_overview();
    assert_eq!(overview.history.len(), 1);

    fs::write(temp.path().join("a.txt"), "edited")?;
    repo.status()?;
    git(temp.path(), &["add", "a.txt"])?;
    assert!(is_known(&repo)?);
    let same_repo = repo.clone();
    assert_eq!(same_repo.refs_overview(), overview);

    same_repo.forget_refs();
    assert!(!is_known(&repo)?);
    assert_eq!(repo.refs_overview(), overview);
    Ok(())
}

#[test]
fn changes_from_other_programs_are_noticed() -> TestResult {
    let temp = tempdir()?;
    let root = temp.path().join("main");
    init(&root)?;
    let repo = GitRepo::discover(&root)?;

    assert_noticed(&repo, || commit(&root, "two"))?;
    assert_noticed(&repo, || {
        git(&root, &["commit", "-q", "--amend", "-m", "2"])
    })?;
    assert_noticed(&repo, || git(&root, &["branch", "feature/deep/name"]))?;
    assert_noticed(&repo, || git(&root, &["switch", "-q", "feature/deep/name"]))?;
    assert_noticed(&repo, || {
        git(&root, &["branch", "-q", "--set-upstream-to=main"])
    })?;
    assert_noticed(&repo, || git(&root, &["branch", "-qm", "renamed"]))?;
    assert_noticed(&repo, || git(&root, &["tag", "v1"]))?;
    git(&root, &["pack-refs", "--all"])?;
    assert_noticed(&repo, || git(&root, &["tag", "-d", "v1"]))?;
    for text in ["stash 1", "stash 2"] {
        fs::write(root.join("a.txt"), text)?;
        assert_noticed(&repo, || git(&root, &["stash", "push", "-qm", text]))?;
    }
    // Only the stash log changes: the newest entry stays the same.
    assert_noticed(&repo, || git(&root, &["stash", "drop", "-q", "stash@{1}"]))
}

#[test]
fn linked_worktrees_share_refs_but_not_a_running_merge() -> TestResult {
    let temp = tempdir()?;
    let root = temp.path().join("main");
    let linked = temp.path().join("linked");
    init(&root)?;
    let linked_arg = linked.to_str().ok_or("path")?;
    git(&root, &["worktree", "add", "-qb", "side", linked_arg])?;
    let repo = GitRepo::discover(&root)?;
    let side = GitRepo::discover(&linked)?;

    assert_noticed(&repo, || commit(&linked, "side"))?;
    assert_noticed(&side, || commit(&root, "main"))?;
    git(&linked, &["switch", "-q", "--detach"])?;
    assert_noticed(&repo, || commit(&linked, "detached"))?;

    assert!(git(&linked, &["merge", "main"]).is_err(), "conflict");
    assert!(side.status()?.in_merge);
    assert!(!repo.status()?.in_merge);
    git(&linked, &["merge", "--abort"])?;
    assert!(!side.status()?.in_merge);

    assert!(git(&linked, &["rebase", "main"]).is_err(), "conflict");
    assert!(side.status()?.in_rebase);
    assert!(!repo.status()?.in_rebase);
    Ok(())
}

#[test]
fn reftable_repositories_are_watched_too() -> TestResult {
    let temp = tempdir()?;
    let root = temp.path().join("main");
    let linked = temp.path().join("linked");
    fs::create_dir(&root)?;
    if git(&root, &["init", "-q", "--ref-format=reftable"]).is_err() {
        return Ok(()); // Git before 2.45.
    }
    commit(&root, "one")?;
    let linked_arg = linked.to_str().ok_or("path")?;
    git(&root, &["worktree", "add", "-q", "--detach", linked_arg])?;
    let repo = GitRepo::discover(&root)?;
    assert_noticed(&repo, || git(&root, &["branch", "side"]))?;
    assert_noticed(&repo, || commit(&linked, "detached"))
}

#[test]
fn unknown_layouts_are_left_to_git() -> TestResult {
    let temp = tempdir()?;
    assert_eq!(GitDirs::of(temp.path()), None);
    fs::write(temp.path().join(".git"), "gitdir: missing\n")?;
    assert_eq!(GitDirs::of(temp.path()), None);
    assert_eq!(GitDirs::of(Path::new("ssh://devbox/srv/app")), None);
    Ok(())
}

/// A branch list that cannot be read is empty like one without branches, so the reason comes
/// along, and the next call asks Git again.
#[test]
fn an_unreadable_part_names_its_reason_and_is_not_remembered() -> TestResult {
    let temp = tempdir()?;
    let root = temp.path().join("main");
    init(&root)?;
    let repo = GitRepo::discover(&root)?;
    assert_eq!(repo.refs_overview().problem, None);

    let head = root.join(".git/HEAD");
    let before = fs::read(&head)?;
    fs::write(&head, "damaged\n")?;
    let broken = repo.refs_overview();
    assert_eq!(broken.branches, []);
    assert!(broken.problem.is_some());

    fs::write(&head, before)?;
    let fixed = repo.refs_overview();
    assert_eq!((fixed.branches.len(), fixed.problem), (1, None));
    Ok(())
}
