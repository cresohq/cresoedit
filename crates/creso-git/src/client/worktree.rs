use super::GitRepo;
use std::fs;
use std::path::{Component, Path};
use std::process::Command;

use crate::GitError;
use crate::hunks::{
    DiffHunk, HunkApplyMode, build_single_hunk_patch, ensure_hunk_body, parse_unified_hunks,
};
use crate::parser::build_untracked_unified_patch;

impl GitRepo {
    /// Returns a unified diff patch for `rel_path` (staged, unstaged, or untracked).
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if Git diff or file reading fails.
    pub fn diff_file(
        &self,
        rel_path: &str,
        staged: bool,
        untracked: bool,
    ) -> Result<String, GitError> {
        if untracked {
            let full = self.root.join(rel_path);
            let content = fs::read_to_string(&full)?;
            return Ok(build_untracked_unified_patch(rel_path, &content));
        }

        let stdout = if staged {
            self.run_git(&["diff", "--cached", "--no-color", "--", rel_path])?
        } else {
            self.run_git(&["diff", "--no-color", "--", rel_path])?
        };
        Ok(String::from_utf8_lossy(&stdout).into_owned())
    }

    /// Reads the `HEAD` revision content of `rel_path` for computing editor gutter markers.
    ///
    /// Returns `Ok(None)` if the file does not exist in `HEAD` (e.g., untracked or unborn repo).
    ///
    /// # Errors
    ///
    /// Returns [`GitError::Io`] if invoking `git` fails.
    pub fn head_file_content(&self, rel_path: &str) -> Result<Option<String>, GitError> {
        let spec = format!("HEAD:{rel_path}");
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(["show", &spec])
            .output()?;

        if !output.status.success() {
            return Ok(None);
        }

        Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned()))
    }

    /// Stages a single file path.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git add` fails.
    pub fn stage_file(&self, rel_path: &str) -> Result<(), GitError> {
        self.run_git(&["add", "--", rel_path])?;
        Ok(())
    }

    /// Stages all working-tree changes and untracked files.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git add -A` fails.
    pub fn stage_all(&self) -> Result<(), GitError> {
        self.run_git(&["add", "-A"])?;
        Ok(())
    }

    /// Unstages a single file path without discarding working-tree edits.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git restore --staged` / `git rm --cached` fails.
    pub fn unstage_file(&self, rel_path: &str) -> Result<(), GitError> {
        if self
            .run_git(&["restore", "--staged", "--", rel_path])
            .is_err()
        {
            // Unborn repository (no HEAD yet): fall back to removing from index.
            self.run_git(&["rm", "--cached", "--", rel_path])?;
        }
        Ok(())
    }

    /// Unstages all staged files.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git reset` fails.
    pub fn unstage_all(&self) -> Result<(), GitError> {
        self.run_git(&["reset"])?;
        Ok(())
    }

    /// Discards unstaged changes to `rel_path` (or removes it if `untracked`).
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if the path escapes the repository or discarding fails.
    pub fn discard_file(&self, rel_path: &str, untracked: bool) -> Result<(), GitError> {
        let path = Path::new(rel_path);
        if path.as_os_str().is_empty()
            || path
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err(GitError::OutsideRepository(self.root.join(path)));
        }
        let pathspec = format!(":(top,literal){rel_path}");
        if untracked {
            self.run_git(&["clean", "-fd", "--", &pathspec])?;
        } else {
            self.run_git(&["restore", "--worktree", "--", &pathspec])?;
        }
        Ok(())
    }

    /// Parses hunks from a unified `patch` for `rel_path` (file headers are ignored).
    pub fn parse_diff_hunks(patch: &str) -> Vec<DiffHunk> {
        parse_unified_hunks(patch)
    }

    /// Applies a single hunk via `git apply` according to `mode`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if the hunk is empty or `git apply` rejects the patch.
    pub fn apply_hunk(
        &self,
        rel_path: &str,
        hunk: &DiffHunk,
        mode: HunkApplyMode,
    ) -> Result<(), GitError> {
        ensure_hunk_body(hunk)?;
        let patch = build_single_hunk_patch(rel_path, hunk);
        let args: &[&str] = match mode {
            HunkApplyMode::Stage => &["apply", "--cached", "--whitespace=nowarn", "-"],
            HunkApplyMode::Unstage => &["apply", "-R", "--cached", "--whitespace=nowarn", "-"],
            HunkApplyMode::Discard => &["apply", "-R", "--whitespace=nowarn", "-"],
        };
        self.run_git_stdin(args, patch.as_bytes())?;
        Ok(())
    }
}
