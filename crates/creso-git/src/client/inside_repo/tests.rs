use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::{TempDir, tempdir};

use super::normalize_relative;
use crate::GitError;
use crate::client::GitRepo;

/// Creates `<temp>/repo` as a Git repository, leaving `<temp>` as the outside directory.
fn repo_in_temp() -> Result<(TempDir, GitRepo), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path().join("repo");
    fs::create_dir(&root)?;
    let status = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["init", "-q", "-b", "main"])
        .status()?;
    if !status.success() {
        return Err("git init failed".into());
    }
    let repo = GitRepo::discover(&root)?;
    Ok((temp, repo))
}

fn is_outside(result: &Result<std::path::PathBuf, GitError>) -> bool {
    matches!(result, Err(GitError::OutsideRepository(_)))
}

#[test]
fn normalize_keeps_paths_that_stay_inside() {
    assert_eq!(
        normalize_relative(Path::new("src/./lib.rs")),
        Some("src/lib.rs".into())
    );
    assert_eq!(
        normalize_relative(Path::new("missing/../file.rs")),
        Some("file.rs".into())
    );
    assert_eq!(
        normalize_relative(Path::new("a/b/../../c")),
        Some("c".into())
    );
}

#[test]
fn normalize_rejects_escaping_absolute_and_empty_paths() {
    for path in [
        "",
        ".",
        "..",
        "../file",
        "missing/../../file",
        "a/../b/../../file",
        "dir/..",
        "/etc/passwd",
    ] {
        assert_eq!(normalize_relative(Path::new(path)), None, "{path}");
    }
}

#[test]
fn rejects_parent_traversal_through_missing_directory() -> Result<(), Box<dyn Error>> {
    let (temp, repo) = repo_in_temp()?;
    assert!(is_outside(
        &repo.resolve_inside_repo("missing/../../escaped.txt")
    ));
    assert!(is_outside(&repo.resolve_inside_repo("../escaped.txt")));
    assert!(is_outside(&repo.resolve_inside_repo("/tmp/escaped.txt")));

    let result = repo.write_and_stage("missing/../../escaped.txt", "pwned");
    assert!(matches!(result, Err(GitError::OutsideRepository(_))));
    assert!(!temp.path().join("escaped.txt").exists());
    assert!(!repo.root().join("missing").exists());
    Ok(())
}

#[test]
fn accepts_new_files_in_missing_directories() -> Result<(), Box<dyn Error>> {
    let (_temp, repo) = repo_in_temp()?;
    let full = repo.resolve_inside_repo("new/dir/./file.rs")?;
    assert_eq!(full, repo.root().join("new/dir/file.rs"));
    let full = repo.resolve_inside_repo("missing/../file.rs")?;
    assert_eq!(full, repo.root().join("file.rs"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn rejects_symlinks_that_point_outside() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::symlink;

    let (temp, repo) = repo_in_temp()?;
    let outside = temp.path().join("outside");
    fs::create_dir(&outside)?;
    symlink(&outside, repo.root().join("link"))?;
    symlink(outside.join("target.txt"), repo.root().join("dangling"))?;

    assert!(is_outside(&repo.resolve_inside_repo("link/file.txt")));
    assert!(is_outside(
        &repo.resolve_inside_repo("link/missing/file.txt")
    ));
    assert!(is_outside(&repo.resolve_inside_repo("dangling")));
    assert!(!outside.join("target.txt").exists());
    Ok(())
}
