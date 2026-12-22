//! Read-only helpers used by local file history to reconstruct earlier working-tree content.

use std::collections::HashSet;
use std::io::Write;
use std::process::{Command, Stdio};
use std::thread;

use tracing::debug;

use super::GitRepo;
use crate::GitError;

/// Upper bound of paths passed to a single `git check-ignore` invocation.
const CHECK_IGNORE_BATCH: usize = 256;

/// Arguments of every `git check-ignore` invocation: NUL-separated paths in and out.
const CHECK_IGNORE_ARGS: [&str; 3] = ["check-ignore", "-z", "--stdin"];

impl GitRepo {
    /// Returns the full object ID of `HEAD`, or `None` in a repository without commits.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::Io`] if `git` cannot be started.
    pub fn head_oid(&self) -> Result<Option<String>, GitError> {
        let mut command = self.git_command();
        command.args(["rev-parse", "-q", "--verify", "HEAD^{commit}"]);
        let output = super::git_output(command)?;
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
    /// Tracked files are never reported as ignored, matching `git status`. Paths are passed
    /// NUL-separated on stdin, so names with quotes, backslashes, tabs, or line breaks match.
    /// A path Git refuses to check (for example one beyond a symbolic link or inside a
    /// submodule) is reported as not ignored without affecting the other paths.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git check-ignore` cannot run or fails for a reason other than
    /// a rejected path (for example when Git refuses to open the repository).
    pub fn ignored_paths(&self, rel_paths: &[String]) -> Result<HashSet<String>, GitError> {
        let mut ignored = HashSet::new();
        for batch in rel_paths.chunks(CHECK_IGNORE_BATCH) {
            self.collect_ignored(batch, &mut ignored)?;
        }
        Ok(ignored)
    }

    /// Adds the ignored paths of `batch` to `ignored`, halving the batch whenever Git rejects
    /// one of its paths.
    fn collect_ignored(
        &self,
        batch: &[String],
        ignored: &mut HashSet<String>,
    ) -> Result<(), GitError> {
        match self.check_ignore(batch)? {
            CheckIgnore::Ignored(paths) => {
                ignored.extend(paths);
                Ok(())
            }
            CheckIgnore::Rejected(stderr) => {
                let mid = batch.len() / 2;
                if mid == 0 {
                    // Git names a rejected pathspec in its error. Any other fatal error (such as
                    // a repository Git refuses to open) is not about this path.
                    return match batch.first() {
                        Some(path) if stderr.contains(path.as_str()) => {
                            debug!(path, stderr, "git check-ignore rejected path");
                            Ok(())
                        }
                        _ => Err(GitError::command_failed(
                            &CHECK_IGNORE_ARGS,
                            String::new(),
                            stderr,
                        )),
                    };
                }
                let (left, right) = batch.split_at(mid);
                self.collect_ignored(left, ignored)?;
                self.collect_ignored(right, ignored)
            }
        }
    }

    /// Runs one `git check-ignore -z --stdin` for `batch`.
    fn check_ignore(&self, batch: &[String]) -> Result<CheckIgnore, GitError> {
        let args = CHECK_IGNORE_ARGS;
        let mut input = Vec::with_capacity(batch.iter().map(|path| path.len() + 1).sum());
        for path in batch {
            input.extend_from_slice(path.as_bytes());
            input.push(0);
        }
        // Bound to a name: a remote command holds its connection slot until Git ends.
        let mut command = self.base_command(&args)?;
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdin = child.stdin.take();
        // Write from a separate thread: Git answers per path, so its output can fill the pipe
        // before all input is written.
        let output = thread::scope(|scope| {
            let writer = scope.spawn(move || {
                if let Some(mut handle) = stdin {
                    // Git closes stdin early when it rejects a path; the exit status reports that.
                    if let Err(err) = handle.write_all(&input) {
                        debug!(?err, "git check-ignore stopped reading paths");
                    }
                }
            });
            let output = child.wait_with_output();
            if writer.join().is_err() {
                debug!("git check-ignore input writer panicked");
            }
            output
        })?;
        command.note_exit(output.status);
        match output.status.code() {
            Some(0) => Ok(CheckIgnore::Ignored(parse_nul_separated(&output.stdout))),
            // Exit code 1 means none of the paths are ignored.
            Some(1) => Ok(CheckIgnore::Ignored(Vec::new())),
            // Exit code 128 is a fatal error, e.g. a path beyond a symbolic link.
            Some(128) => Ok(CheckIgnore::Rejected(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            )),
            _ => {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                Err(GitError::command_failed(&args, String::new(), stderr))
            }
        }
    }

    fn git_command(&self) -> Command {
        let mut command = super::new_git_command();
        command
            .arg("-C")
            .arg(&self.root)
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0");
        command
    }
}

/// Outcome of a single `git check-ignore` batch.
enum CheckIgnore {
    /// The ignored paths of the batch (possibly none).
    Ignored(Vec<String>),
    /// Git refused at least one path of the batch; carries its error output.
    Rejected(String),
}

/// Splits NUL-terminated `git -z` output into paths, skipping empty entries.
fn parse_nul_separated(stdout: &[u8]) -> Vec<String> {
    stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .collect()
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
mod tests;
