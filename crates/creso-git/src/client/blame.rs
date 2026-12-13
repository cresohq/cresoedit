use tracing::debug;

use super::GitRepo;
use crate::{FileBlame, GitError, parse_blame_porcelain};

impl GitRepo {
    /// Returns per-line Git blame metadata for `rel_path` at `HEAD`.
    ///
    /// Returns `Ok(None)` when `rel_path` is not present in `HEAD` (for example an untracked file,
    /// a newly staged file before its first commit, or an unborn repository).
    ///
    /// # Errors
    ///
    /// Returns [`GitError::OutsideRepository`] if `rel_path` escapes the repository root, or
    /// [`GitError::Io`] if launching `git` fails.
    pub fn blame_head_file(&self, rel_path: &str) -> Result<Option<FileBlame>, GitError> {
        let _ = self.resolve_inside_repo(rel_path)?;
        debug!(repo = %self.root.display(), path = rel_path, "Executing git blame");

        let mut command = super::new_git_command();
        command
            .arg("-C")
            .arg(&self.root)
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(["blame", "--porcelain", "HEAD", "--", rel_path]);
        let output = super::git_output(command)?;

        if !output.status.success() {
            return Ok(None);
        }

        Ok(Some(parse_blame_porcelain(&output.stdout)))
    }
}
