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
    /// Returns `Ok(None)` when the revision confirms the path is absent.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if the revision or its file contents cannot be read, including
    /// paths inside a submodule whose files are outside this repository's tree.
    pub fn worktree_blob(&self, rev: &str, rel_path: &str) -> Result<Option<Vec<u8>>, GitError> {
        let spec = format!("{rev}:{rel_path}");
        match self.run_git_once(&["cat-file", "--filters", &spec]) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err @ GitError::CommandFailed { .. }) => {
                // A failed filtered read could also be a broken filter, a missing object, or a
                // gitlink to a submodule. Check the revision's tree before declaring absence.
                let mut args = vec![
                    "--literal-pathspecs",
                    "ls-tree",
                    "-t",
                    "--full-tree",
                    "-z",
                    rev,
                    "--",
                    rel_path,
                ];
                args.extend(
                    rel_path
                        .match_indices('/')
                        .filter_map(|(end, _)| rel_path.get(..end)),
                );
                let tree_entries = self.run_git_once(&args)?;
                if tree_entries
                    .split(|byte| *byte == 0)
                    .any(|entry| has_baseline_entry(entry, rel_path.as_bytes()))
                {
                    return Err(err);
                }
                Ok(None)
            }
            Err(err) => Err(err),
        }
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
        let mut command = super::new_git_command();
        command
            .arg("-C")
            .arg(&self.root)
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null());
        command
    }
}

/// Whether an entry protects a path from being mistaken for a newly created file.
fn has_baseline_entry(entry: &[u8], rel_path: &[u8]) -> bool {
    let mut fields = entry.splitn(2, |byte| *byte == b'\t');
    let Some((metadata, path)) = fields.next().zip(fields.next()) else {
        return false;
    };
    path == rel_path
        || (!metadata.starts_with(b"040000 ")
            && rel_path
                .strip_prefix(path)
                .is_some_and(|suffix| suffix.starts_with(b"/")))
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
        assert!(
            repo.worktree_blob("invalid-revision", "missing.txt")
                .is_err()
        );

        let ignored = repo.ignored_paths(&["debug.log".into(), "a.txt".into()])?;
        assert!(ignored.contains("debug.log"));
        assert!(!ignored.contains("a.txt"));
        assert!(repo.ignored_paths(&["a.txt".into()])?.is_empty());
        Ok(())
    }

    #[test]
    fn a_failed_smudge_filter_does_not_make_a_tracked_file_missing() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        git(dir.path(), &["init", "-q"])?;
        fs::create_dir(dir.path().join("docs"))?;
        fs::write(dir.path().join("docs/note.txt"), "committed\n")?;
        git(dir.path(), &["add", "."])?;
        git(dir.path(), &["commit", "-q", "-m", "init"])?;
        fs::write(
            dir.path().join(".gitattributes"),
            "docs/note.txt filter=broken\n",
        )?;
        git(dir.path(), &["config", "filter.broken.smudge", "exit 1"])?;
        git(dir.path(), &["config", "filter.broken.required", "true"])?;

        let repo = GitRepo::discover(dir.path())?;
        assert!(repo.worktree_blob("HEAD", "docs/note.txt").is_err());
        assert_eq!(repo.worktree_blob("HEAD", "docs/new.txt")?, None);
        Ok(())
    }
}
