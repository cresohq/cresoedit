//! Read-only helpers used by local file history to reconstruct earlier working-tree content.

use std::collections::HashSet;
use std::process::{Command, Stdio};

use super::GitRepo;
use crate::GitError;

/// Upper bound of paths passed to a single `git check-ignore` invocation.
const CHECK_IGNORE_BATCH: usize = 256;

impl GitRepo {
    /// Returns the full object ID of `HEAD`, or `None` in a repository without commits.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::Io`] if `git` cannot be started.
    pub fn head_oid(&self) -> Result<Option<String>, GitError> {
        let output = self
            .git_command()
            .args(["rev-parse", "-q", "--verify", "HEAD^{commit}"])
            .output()?;
        if !output.status.success() {
            return Ok(None);
        }
        let oid = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        Ok((!oid.is_empty()).then_some(oid))
    }

    /// Reads `rel_path` at `rev` the way `git checkout` would write it to the working tree
    /// (applying end-of-line conversion and smudge filters).
    ///
    /// Returns `Ok(None)` when the path does not exist in that revision.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::Io`] if `git` cannot be started.
    pub fn worktree_blob(&self, rev: &str, rel_path: &str) -> Result<Option<Vec<u8>>, GitError> {
        let spec = format!("{rev}:{rel_path}");
        let output = self
            .git_command()
            .args(["cat-file", "--filters", &spec])
            .output()?;
        if !output.status.success() {
            return Ok(None);
        }
        Ok(Some(output.stdout))
    }

    /// Returns the subset of repository-relative `rel_paths` that Git ignores.
    ///
    /// Tracked files are never reported as ignored, matching `git status`. Paths containing a
    /// line break are never reported.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git check-ignore` fails for a reason other than "nothing ignored".
    pub fn ignored_paths(&self, rel_paths: &[String]) -> Result<HashSet<String>, GitError> {
        let mut ignored = HashSet::new();
        for batch in rel_paths.chunks(CHECK_IGNORE_BATCH) {
            let output = self
                .git_command()
                .args(["-c", "core.quotePath=false", "check-ignore", "--"])
                .args(batch)
                .output()?;
            // Exit code 1 means none of the paths are ignored.
            match output.status.code() {
                Some(0) => {}
                Some(1) => continue,
                _ => {
                    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                    return Err(GitError::command_failed(
                        &["check-ignore"],
                        String::new(),
                        stderr,
                    ));
                }
            }
            ignored.extend(
                output
                    .stdout
                    .split(|byte| *byte == b'\n')
                    .filter(|path| !path.is_empty())
                    .map(|path| String::from_utf8_lossy(path).into_owned()),
            );
        }
        Ok(ignored)
    }

    fn git_command(&self) -> Command {
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(&self.root)
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null());
        command
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;
    use std::process::Command;

    use crate::GitRepo;

    fn git(dir: &std::path::Path, args: &[&str]) -> Result<(), Box<dyn Error>> {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(args)
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("git {args:?} failed").into())
        }
    }

    #[test]
    fn reads_head_blobs_and_ignored_paths() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        git(dir.path(), &["init", "-q"])?;
        let repo = GitRepo::discover(dir.path())?;
        assert_eq!(repo.head_oid()?, None);

        fs::write(dir.path().join(".gitignore"), "*.log\n")?;
        fs::write(dir.path().join("a.txt"), "committed\n")?;
        git(dir.path(), &["add", "."])?;
        git(dir.path(), &["commit", "-q", "-m", "init"])?;
        fs::write(dir.path().join("a.txt"), "changed\n")?;

        let head = repo.head_oid()?.ok_or("missing HEAD")?;
        assert_eq!(
            repo.worktree_blob(&head, "a.txt")?.as_deref(),
            Some(&b"committed\n"[..])
        );
        assert_eq!(repo.worktree_blob(&head, "missing.txt")?, None);

        let ignored = repo.ignored_paths(&["debug.log".into(), "a.txt".into()])?;
        assert!(ignored.contains("debug.log"));
        assert!(!ignored.contains("a.txt"));
        assert!(repo.ignored_paths(&["a.txt".into()])?.is_empty());
        Ok(())
    }
}
