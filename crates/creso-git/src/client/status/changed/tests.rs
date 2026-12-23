use std::cell::Cell;
use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use proptest::prelude::*;
use proptest::test_runner::{Config, TestCaseError, TestRunner};
use tempfile::{TempDir, tempdir};

use crate::{GitRepo, RepoSummary};

/// Files the tests write; the first five are committed.
const FILES: [&str; 9] = [
    "a.txt",
    "b.txt",
    "src/a.rs",
    "src/deep/b.rs",
    "src-old/c.rs",
    "src/new file.rs",
    "x/y/z.txt",
    "x.log",
    "src/[a].rs",
];

type TestResult = Result<(), Box<dyn Error>>;

fn git(dir: &Path, args: &[&str]) -> TestResult {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Creso Test", "-c", "user.email=t@creso.dev"])
        .args(["-c", "protocol.file.allow=always"])
        .args(args)
        .output()?;
    if !out.status.success() {
        return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&out.stderr)).into());
    }
    Ok(())
}

fn write(root: &Path, name: &str, text: &str) -> TestResult {
    let path = root.join(name);
    fs::create_dir_all(path.parent().ok_or("no folder")?)?;
    Ok(fs::write(path, text)?)
}

/// Git reads a file again, and writes the index, while both are from the same second.
fn make_older(path: &Path) -> TestResult {
    let file = fs::File::options().write(true).open(path)?;
    Ok(file.set_modified(SystemTime::now() - Duration::from_secs(60))?)
}

/// A repository with a few committed files in folders, and a handle that knows its status.
fn repository() -> Result<(TempDir, GitRepo), Box<dyn Error>> {
    let dir = tempdir()?;
    git(dir.path(), &["init", "-q", "-b", "main"])?;
    for name in [
        "a.txt",
        "b.txt",
        "src/a.rs",
        "src/deep/b.rs",
        "src-old/c.rs",
    ] {
        write(
            dir.path(),
            name,
            &format!("{name}\nsecond line\nthird line\n"),
        )?;
    }
    write(dir.path(), ".gitignore", "*.log\n")?;
    for name in FILES.iter().take(5).chain(&[".gitignore"]) {
        make_older(&dir.path().join(name))?;
    }
    git(dir.path(), &["add", "-A"])?;
    git(dir.path(), &["commit", "-qm", "one"])?;
    let repo = GitRepo::discover(dir.path())?;
    repo.status()?;
    Ok((dir, repo))
}

fn set_full_status_duration(repo: &GitRepo, took: Duration) {
    let mut state = repo.status_cache.lock();
    if let Some(snapshot) = state.snapshot.as_mut().and_then(Arc::get_mut) {
        snapshot.full_took = took;
    }
}

fn paths(repo: &GitRepo, names: &[&str]) -> BTreeSet<PathBuf> {
    names.iter().map(|name| repo.root().join(name)).collect()
}

/// The status of the whole project, read without refreshing the index.
fn fresh(repo: &GitRepo) -> Result<RepoSummary, Box<dyn Error>> {
    let mut args = vec!["--no-optional-locks", "status", "--porcelain=v2"];
    args.extend(["--branch", "-z", "-uall"]);
    Ok(repo.parse_status(&repo.run_git(&args)?))
}

/// Checks that `names` can be read on their own and give the full status.
fn assert_partial(repo: &GitRepo, names: &[&str]) -> TestResult {
    let partial = repo.changed_status(&paths(repo, names));
    assert_eq!(partial.ok_or("looked at everything")?, fresh(repo)?);
    Ok(())
}

/// Checks that the whole project is looked at after `names` changed.
fn assert_full(repo: &GitRepo, names: &[&str]) -> TestResult {
    let changed = paths(repo, names);
    assert_eq!(repo.changed_status(&changed), None);
    let status = repo.status_after_changes(repo.root(), &changed)?;
    assert_eq!(status, fresh(repo)?);
    Ok(())
}

#[test]
fn single_changes_match_the_full_status() -> TestResult {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    write(root, "a.txt", "edited\n")?;
    assert_partial(&repo, &["a.txt"])?;
    write(root, "new/one.txt", "new\n")?;
    write(root, "new.txt", "new\n")?;
    assert_partial(&repo, &["new/one.txt", "new.txt"])?;
    write(root, "ignored.log", "log\n")?;
    assert_partial(&repo, &["ignored.log"])?;
    fs::remove_file(root.join("src/deep/b.rs"))?;
    assert_partial(&repo, &["src/deep/b.rs"])?;
    write(root, "a.txt", "a.txt\nsecond line\nthird line\n")?;
    assert_partial(&repo, &["a.txt"])?;
    assert_eq!(repo.status()?.unstaged.len(), 1);
    Ok(())
}

#[test]
fn changes_outside_the_watched_folder_need_the_full_status() -> TestResult {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    write(root, "a.txt", "nobody reports this\n")?;
    write(root, "src/a.rs", "edited\n")?;
    let changed = paths(&repo, &["src/a.rs"]);
    let shows_unreported = |watched: &Path| -> Result<bool, Box<dyn Error>> {
        let status = repo.status_after_changes(watched, &changed)?;
        Ok(status.unstaged.iter().any(|entry| entry.path == "a.txt"))
    };
    assert!(!shows_unreported(root)?);
    assert!(!shows_unreported(root.parent().ok_or("no parent")?)?);
    assert!(shows_unreported(&root.join("src"))?);
    Ok(())
}

#[test]
fn without_changes_only_a_slow_full_status_is_used_again() -> TestResult {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    set_full_status_duration(&repo, Duration::from_secs(1));
    write(root, "a.txt", "edited\n")?;
    assert_partial(&repo, &["a.txt"])?;
    assert_partial(&repo, &[])?;
    // The branch is still read.
    git(root, &["checkout", "-qb", "other"])?;
    assert_eq!(
        repo.status_after_changes(root, &BTreeSet::new())?.branch,
        "other"
    );
    set_full_status_duration(&repo, Duration::from_secs(1));
    git(root, &["add", "a.txt"])?;
    assert_full(&repo, &[])?;
    set_full_status_duration(&repo, Duration::ZERO);
    assert_full(&repo, &[])
}

/// Git keeps the names from the index when only the case changes on a disk that ignores it.
#[test]
fn names_can_differ_from_the_index_in_case() -> TestResult {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    fs::rename(root.join("a.txt"), root.join("A.txt"))?;
    fs::rename(root.join("src"), root.join("Src"))?;
    assert_partial(&repo, &["a.txt", "A.txt", "src", "Src"])?;
    write(root, "A.txt", "edited\n")?;
    write(root, "Src/a.rs", "edited\n")?;
    write(root, "Src/new.rs", "new\n")?;
    assert_partial(&repo, &["A.txt", "Src/a.rs", "Src/new.rs"])?;
    write(root, "A.txt", "a.txt\nsecond line\nthird line\n")?;
    assert_partial(&repo, &["A.txt"])
}

#[test]
fn folders_are_read_with_everything_in_them() -> TestResult {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    fs::rename(root.join("src"), root.join("lib"))?;
    assert_partial(&repo, &["src", "lib"])?;
    write(root, "lib/x/y.txt", "new\n")?;
    assert_partial(&repo, &["lib/x"])?;
    // Only a file is named although its whole folder is gone.
    fs::remove_dir_all(root.join("lib"))?;
    assert_partial(&repo, &["lib/x/y.txt"])
}

#[test]
fn staged_renames_keep_their_old_name() -> TestResult {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    git(root, &["mv", "a.txt", "moved.txt"])?;
    write(root, "moved.txt", "a.txt\nsecond line\nthird line\nmore\n")?;
    assert_full(&repo, &["moved.txt"])?;
    write(
        root,
        "moved.txt",
        "a.txt\nsecond line\nthird line\nmore text\n",
    )?;
    write(root, "a.txt", "again\n")?;
    assert_partial(&repo, &["moved.txt", "a.txt"])?;
    let summary = repo.status()?;
    let entry = summary.unstaged.first().ok_or("no change")?;
    assert_eq!(entry.original_path.as_deref(), Some("a.txt"));
    Ok(())
}

#[test]
fn changes_of_the_index_commit_or_rules_need_the_full_status() -> TestResult {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    write(root, "a.txt", "staged\n")?;
    write(root, "x.tmp", "x\n")?;
    git(root, &["add", "a.txt"])?;
    assert_full(&repo, &["x.tmp"])?;
    git(root, &["commit", "-qm", "two"])?;
    repo.status()?;
    // Moves the branch and leaves the index as it is.
    git(root, &["reset", "-q", "--soft", "HEAD~1"])?;
    assert_full(&repo, &["b.txt"])?;
    write(root, ".git/info/exclude", "*.tmp\n")?;
    assert_full(&repo, &["b.txt"])?;
    write(root, ".gitignore", "*.txt\n")?;
    assert_full(&repo, &[".gitignore"])?;
    git(root, &["config", "core.fileMode", "false"])?;
    assert_full(&repo, &["b.txt"])
}

#[test]
fn unusual_changes_need_the_full_status() -> TestResult {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    assert_full(&repo, &["."])?;
    assert_full(&repo, &["../elsewhere.txt"])?;
    let many: Vec<String> = (0..=super::MAX_CHANGED).map(|n| format!("{n}.x")).collect();
    assert_full(&repo, &many.iter().map(String::as_str).collect::<Vec<_>>())?;
    // Renames between the index and the working tree.
    write(root, "planned.txt", "a.txt\nsecond line\nthird line\n")?;
    git(root, &["add", "-N", "planned.txt"])?;
    repo.status()?;
    fs::remove_file(root.join("a.txt"))?;
    assert_full(&repo, &["a.txt"])
}

#[test]
fn nested_repositories_need_the_full_status() -> TestResult {
    let (_dir, repo) = repository()?;
    let (other, _) = repository()?;
    let root = repo.root();
    git(root, &["clone", "-q", ".", "nested"])?;
    repo.status()?;
    write(root, "nested/a.txt", "edited\n")?;
    assert_full(&repo, &["nested/a.txt"])?;
    write(root, "b.txt", "edited\n")?;
    assert_partial(&repo, &["b.txt"])?;
    let url = other.path().to_string_lossy().into_owned();
    git(root, &["submodule", "add", "-q", &url, "sub"])?;
    git(root, &["commit", "-qm", "submodule"])?;
    repo.status()?;
    git(
        &root.join("sub"),
        &["commit", "-qm", "two", "--allow-empty"],
    )?;
    write(root, "a.txt", "edited\n")?;
    assert_full(&repo, &["a.txt"])?;
    assert!(
        repo.status()?
            .unstaged
            .iter()
            .any(|entry| entry.path == "sub")
    );
    Ok(())
}

#[test]
fn conflicts_stay_while_the_files_are_edited() -> TestResult {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    git(root, &["checkout", "-qb", "side"])?;
    write(root, "a.txt", "side\n")?;
    git(root, &["commit", "-qam", "side"])?;
    git(root, &["checkout", "-q", "main"])?;
    write(root, "a.txt", "main\n")?;
    git(root, &["commit", "-qam", "main"])?;
    assert!(git(root, &["merge", "side"]).is_err());
    repo.status()?;
    repo.status()?;
    write(root, "a.txt", "resolved\n")?;
    write(root, "b.txt", "edited\n")?;
    assert_partial(&repo, &["a.txt", "b.txt"])?;
    let summary = repo.status()?;
    assert!(summary.in_merge);
    assert_eq!(summary.conflicted.len(), 1);
    Ok(())
}

#[cfg(unix)]
#[test]
fn links_count_themselves_and_as_their_target() -> TestResult {
    let (_dir, repo) = repository()?;
    let root = repo.root();
    std::os::unix::fs::symlink("src", root.join("link"))?;
    assert_partial(&repo, &["link"])?;
    write(root, "src/a.rs", "through a link\n")?;
    assert_partial(&repo, &["link/a.rs"])?;
    std::os::unix::fs::symlink("b.txt", root.join("file-link"))?;
    write(root, "b.txt", "through a link\n")?;
    assert_partial(&repo, &["file-link"])
}

#[test]
fn a_status_read_meanwhile_is_not_mixed_with_an_older_one() -> TestResult {
    let (_dir, repo) = repository()?;
    let slow = repo.status_cache.begin(repo.root());
    let summary = repo.status()?;
    repo.status_cache
        .finish(slow, b"# branch.oid 1234\0", &summary);
    assert_full(&repo, &["a.txt"])
}

/// One change another program could make, as numbers that pick a file and what happens to it.
fn change(root: &Path, action: u8, file: usize, text: u8) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let name = FILES.get(file % FILES.len()).ok_or("no file")?;
    let path = root.join(name);
    match action {
        // Sometimes the committed text again.
        0..=4 if text == 0 => write(root, name, &format!("{name}\nsecond line\nthird line\n"))?,
        0..=4 => write(root, name, &"line\n".repeat(text.into()))?,
        5 | 6 => {
            let _ = fs::remove_file(&path);
        }
        7 => {
            let target = root.join(format!("moved-{text}"));
            let folder = path.parent().filter(|folder| *folder != root);
            let source = folder.unwrap_or(&path);
            let _ = fs::rename(source, &target);
            return Ok(vec![source.to_path_buf(), target]);
        }
        8 => {
            let _ = git(root, &["add", "-A", "--", name]);
        }
        _ => git(root, &["commit", "-qm", "more", "--allow-empty"])?,
    }
    // Staging and commits are not reported, as in the app.
    Ok(if action < 8 { vec![path] } else { Vec::new() })
}

#[test]
fn any_changes_give_the_same_as_the_full_status() {
    let steps = prop::collection::vec((0u8..10, 0usize..9, 0u8..4), 1..12);
    let mut runner = TestRunner::new(Config {
        cases: 12,
        failure_persistence: None,
        ..Config::default()
    });
    let partial = Cell::new(0);
    let outcome = runner.run(&steps, |steps| {
        let fail = |err: Box<dyn Error>| TestCaseError::fail(err.to_string());
        let (_dir, repo) = repository().map_err(fail)?;
        let mut changed = BTreeSet::new();
        for (action, file, text) in steps {
            changed.extend(change(repo.root(), action, file, text).map_err(fail)?);
            // Several changes can arrive together.
            if text == 3 {
                continue;
            }
            let expected = fresh(&repo).map_err(fail)?;
            if let Some(status) = repo.changed_status(&changed) {
                partial.set(partial.get() + 1);
                prop_assert_eq!(status, expected);
            } else {
                let status = repo.status().map_err(|err| fail(err.into()))?;
                prop_assert_eq!(status, expected);
            }
            changed.clear();
        }
        Ok(())
    });
    assert!(outcome.is_ok(), "{outcome:?}");
    assert!(partial.get() > 0, "looked at everything every time");
}
