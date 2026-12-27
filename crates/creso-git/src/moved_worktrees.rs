//! Reconnects linked worktrees after their folders were renamed.
//!
//! A repository and its linked worktrees name each other by path: `.git/worktrees/<id>/gitdir`
//! points to the worktree's `.git` file, which points back. `git worktree repair` cannot fix
//! both sides when the repository and the worktree moved together, so this rewrites them.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

use creso_core::FolderMove;

const GITDIR_PREFIX: &str = "gitdir:";

/// Updates the links between the repository or worktree whose folder is now at `project.to()`
/// and its counterparts. `folders` lists every folder that moved, including the project.
///
/// Blocking. Does nothing for a folder that is not the root of a repository or worktree.
///
/// # Errors
///
/// Returns the first I/O error; every other link is still updated.
pub fn reconnect_moved_worktrees(project: &FolderMove, folders: &[FolderMove]) -> io::Result<()> {
    let project = &as_git_writes(project);
    let folders: &[FolderMove] = &folders.iter().map(as_git_writes).collect::<Vec<_>>();
    let dot_git = project.to().join(".git");
    if dot_git.is_file() {
        return reconnect_to_repository(&dot_git, folders);
    }
    let admin_root = dot_git.join("worktrees");
    let entries = match fs::read_dir(&admin_root) {
        Ok(entries) => entries,
        Err(err) if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(());
        }
        Err(err) => return Err(err),
    };
    let old_admin_root = project.from().join(".git").join("worktrees");
    let mut first_error = None;
    for entry in entries {
        let result = entry.and_then(|entry| {
            reconnect_worktree(
                &entry.path(),
                &old_admin_root.join(entry.file_name()),
                folders,
            )
        });
        if let Err(err) = result {
            first_error.get_or_insert(err);
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// The project is a linked worktree: tells its repository where it is now.
fn reconnect_to_repository(dot_git: &Path, folders: &[FolderMove]) -> io::Result<()> {
    let text = fs::read_to_string(dot_git)?;
    let Some(admin) = text.trim().strip_prefix(GITDIR_PREFIX) else {
        return Ok(());
    };
    let base = dot_git.parent().unwrap_or_else(|| Path::new("."));
    let admin = rebase(&resolve(base, admin.trim()), folders);
    let link = admin.join("gitdir");
    // A submodule has no such file.
    if link.is_file() {
        fs::write(link, format!("{}\n", git_path(dot_git)))?;
    }
    Ok(())
}

/// Updates one entry of `.git/worktrees`, now at `admin` and formerly at `old_admin`.
fn reconnect_worktree(admin: &Path, old_admin: &Path, folders: &[FolderMove]) -> io::Result<()> {
    let link = admin.join("gitdir");
    let text = match fs::read_to_string(&link) {
        Ok(text) => text,
        Err(err) if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(());
        }
        Err(err) => return Err(err),
    };
    let old_dot_git = resolve(old_admin, text.trim());
    let new_dot_git = rebase(&old_dot_git, folders);
    if new_dot_git != old_dot_git {
        fs::write(&link, format!("{}\n", git_path(&new_dot_git)))?;
    }
    // A worktree that was deleted, or is on a drive that is not connected, stays as it is.
    if new_dot_git.is_file() {
        fs::write(
            &new_dot_git,
            format!("{GITDIR_PREFIX} {}\n", git_path(admin)),
        )?;
    }
    Ok(())
}

/// The move without the `\\?\` that resolved paths start with on Windows: Git writes none.
fn as_git_writes(moved: &FolderMove) -> FolderMove {
    FolderMove::new(
        dunce::simplified(moved.from()),
        dunce::simplified(moved.to()),
    )
}

fn rebase(path: &Path, folders: &[FolderMove]) -> PathBuf {
    folders
        .iter()
        .find_map(|moved| moved.rebase(path))
        .unwrap_or_else(|| path.to_path_buf())
}

/// `path` as seen from `base`, without asking the disk (the old folder is gone).
fn resolve(base: &Path, path: &str) -> PathBuf {
    let mut resolved = PathBuf::new();
    for component in base.join(path).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            other => resolved.push(other),
        }
    }
    resolved
}

/// Git writes forward slashes on every platform.
fn git_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    use creso_core::FolderMove;

    use super::reconnect_moved_worktrees;

    type TestResult = Result<(), Box<dyn Error>>;

    fn git(dir: &Path, args: &[&str]) -> Result<String, Box<dyn Error>> {
        let output = Command::new("git")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(args)
            .current_dir(dir)
            .output()?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
        }
        Ok(String::from_utf8(output.stdout)?)
    }

    fn repository(dir: &Path) -> TestResult {
        fs::create_dir(dir)?;
        git(dir, &["init", "-q"])?;
        git(dir, &["commit", "-q", "--allow-empty", "-m", "First"])?;
        Ok(())
    }

    #[test]
    fn repository_and_worktree_folders_move_together() -> TestResult {
        let temp = tempfile::tempdir()?;
        let base = temp.path().canonicalize()?;
        let (old, new) = (base.join("old"), base.join("new"));
        let (old_data, new_data) = (base.join("data-old"), base.join("data-new"));
        repository(&old)?;
        fs::create_dir(&old_data)?;
        for (path, branch) in [
            ("../data-old/one", "one"),
            ("../beside", "two"),
            ("in", "three"),
        ] {
            git(&old, &["worktree", "add", "-q", "-b", branch, path])?;
        }

        fs::rename(&old, &new)?;
        fs::rename(&old_data, &new_data)?;
        let project = FolderMove::new(&old, &new);
        let folders = [project.clone(), FolderMove::new(&old_data, &new_data)];
        reconnect_moved_worktrees(&project, &folders)?;

        for (path, branch) in [
            (new_data.join("one"), "one"),
            (base.join("beside"), "two"),
            (new.join("in"), "three"),
        ] {
            assert_eq!(git(&path, &["branch", "--show-current"])?.trim(), branch);
        }
        let list = git(&new, &["worktree", "list", "--porcelain"])?;
        assert!(!list.contains("prunable"), "{list}");
        Ok(())
    }

    #[test]
    fn a_renamed_worktree_stays_known_to_its_repository() -> TestResult {
        let temp = tempfile::tempdir()?;
        let base = temp.path().canonicalize()?;
        let (old, new) = (base.join("linked-old"), base.join("linked-new"));
        let main = base.join("main");
        repository(&main)?;
        git(
            &main,
            &["worktree", "add", "-q", "-b", "side", "../linked-old"],
        )?;

        fs::rename(&old, &new)?;
        let project = FolderMove::new(&old, &new);
        reconnect_moved_worktrees(&project, std::slice::from_ref(&project))?;

        let list = git(&main, &["worktree", "list", "--porcelain"])?;
        assert!(list.contains("linked-new"), "{list}");
        assert!(!list.contains("prunable"), "{list}");
        Ok(())
    }

    #[test]
    fn a_folder_without_git_is_left_alone() -> TestResult {
        let temp = tempfile::tempdir()?;
        let project = FolderMove::new(temp.path().join("old"), temp.path());
        reconnect_moved_worktrees(&project, std::slice::from_ref(&project))?;
        Ok(())
    }
}
