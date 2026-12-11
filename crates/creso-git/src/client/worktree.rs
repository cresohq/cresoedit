use super::{GitRepo, literal_pathspec};
use std::fmt::Write as _;
use std::fs;
use std::path::{Component, Path};

use crate::GitError;
use crate::hunks::{
    DiffHunk, HunkApplyMode, ensure_hunk_body, parse_unified_hunks, single_hunk_patch_header,
};
use crate::parser::build_untracked_unified_patch;
use crate::types::ImageDiffBytes;

fn utf8_lossy_owned(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn utf8_lossy_trim(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_owned()
}

fn truncate_commit_diff(combined: &mut String, max_bytes: usize) {
    if combined.len() <= max_bytes {
        return;
    }
    combined.truncate(combined.floor_char_boundary(max_bytes));
    combined.push_str("\n…(truncated)…\n");
}

fn append_commit_diff_section(
    combined: &mut String,
    label: &str,
    stat: &str,
    diff: &str,
    max_chars: usize,
) {
    let _ = writeln!(combined, "{label}:");
    if !stat.is_empty() {
        combined.push_str(stat);
        combined.push('\n');
    }
    if !diff.trim().is_empty() {
        combined.push_str(diff);
        if !diff.ends_with('\n') {
            combined.push('\n');
        }
    }
    truncate_commit_diff(combined, max_chars);
}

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
        self.diff_file_with(rel_path, staged, untracked, |bytes| {
            String::from_utf8_lossy(bytes).into_owned()
        })
    }

    /// Like [`Self::diff_file`], but `decode` turns Git's raw diff output (or an untracked file's
    /// raw content) into text, so files that are not UTF-8 show their own characters.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if Git diff or file reading fails.
    pub fn diff_file_with(
        &self,
        rel_path: &str,
        staged: bool,
        untracked: bool,
        decode: impl FnOnce(&[u8]) -> String,
    ) -> Result<String, GitError> {
        if untracked {
            let full = self.root.join(rel_path);
            let content = decode(&fs::read(&full)?);
            return Ok(build_untracked_unified_patch(rel_path, &content));
        }

        // `diff.external`, `GIT_EXTERNAL_DIFF`, and textconv drivers would replace the unified
        // diff that the viewer parses and hunk staging applies back to the index.
        let pathspec = literal_pathspec(rel_path);
        let stdout = if staged {
            self.run_git(&[
                "diff",
                "--cached",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--",
                &pathspec,
            ])?
        } else {
            self.run_git(&[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--",
                &pathspec,
            ])?
        };
        Ok(decode(&stdout))
    }

    /// Builds a truncated diff summary for AI commit-message generation.
    ///
    /// Prefers staged changes; falls back to unstaged + a short untracked listing.
    /// Uses a handful of Git invocations instead of per-file diffs.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if a Git command fails.
    pub fn commit_message_diff(&self, max_chars: usize) -> Result<String, GitError> {
        let max_chars = max_chars.max(256);
        let mut combined = String::new();

        let staged_stat =
            utf8_lossy_trim(&self.run_git(&["diff", "--cached", "--stat", "--no-color"])?);
        let staged_diff = utf8_lossy_owned(&self.run_git(&[
            "diff",
            "--cached",
            "--no-color",
            "--no-ext-diff",
        ])?);
        if !staged_diff.trim().is_empty() || !staged_stat.is_empty() {
            append_commit_diff_section(
                &mut combined,
                "Staged",
                &staged_stat,
                &staged_diff,
                max_chars,
            );
            return Ok(combined);
        }

        let unstaged_stat = utf8_lossy_trim(&self.run_git(&["diff", "--stat", "--no-color"])?);
        let unstaged_diff =
            utf8_lossy_owned(&self.run_git(&["diff", "--no-color", "--no-ext-diff"])?);
        if !unstaged_diff.trim().is_empty() || !unstaged_stat.is_empty() {
            append_commit_diff_section(
                &mut combined,
                "Unstaged",
                &unstaged_stat,
                &unstaged_diff,
                max_chars,
            );
        }

        let untracked =
            utf8_lossy_owned(&self.run_git(&["ls-files", "--others", "--exclude-standard"])?);
        let untracked_paths: Vec<&str> = untracked
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .take(30)
            .collect();
        if !untracked_paths.is_empty() && combined.len() < max_chars {
            if !combined.is_empty() {
                combined.push('\n');
            }
            combined.push_str("Untracked:\n");
            for path in untracked_paths {
                if combined.len() >= max_chars {
                    break;
                }
                let _ = writeln!(combined, "  {path}");
            }
        }

        truncate_commit_diff(&mut combined, max_chars);
        Ok(combined)
    }

    /// Reads the `HEAD` revision content of `rel_path` for computing editor gutter markers.
    ///
    /// Returns `Ok(None)` if the file does not exist in `HEAD` (e.g., untracked or unborn repo).
    ///
    /// # Errors
    ///
    /// Returns [`GitError::Io`] if invoking `git` fails.
    pub fn head_file_content(&self, rel_path: &str) -> Result<Option<String>, GitError> {
        Ok(self
            .head_file_bytes(rel_path)?
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
    }

    /// Reads the raw `HEAD` revision bytes of `rel_path`, for callers that decode them in the
    /// file's own encoding.
    ///
    /// Returns `Ok(None)` if the file does not exist in `HEAD` (e.g., untracked or unborn repo).
    ///
    /// # Errors
    ///
    /// Returns [`GitError::Io`] if invoking `git` fails.
    pub fn head_file_bytes(&self, rel_path: &str) -> Result<Option<Vec<u8>>, GitError> {
        self.show_blob_bytes(&format!("HEAD:{rel_path}"))
    }

    /// Reads raw blob bytes for a Git object spec such as `HEAD:path` or `:path` (index).
    ///
    /// Returns `Ok(None)` when the path is missing from that revision / the index.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::Io`] if invoking `git` fails at the OS level.
    pub fn show_blob_bytes(&self, spec: &str) -> Result<Option<Vec<u8>>, GitError> {
        let output = super::new_git_command()
            .arg("-C")
            .arg(&self.root)
            .args(["show", spec])
            .output()?;

        if !output.status.success() {
            return Ok(None);
        }

        Ok(Some(output.stdout))
    }

    /// Loads old/new image bytes for a Git change (working tree, index, or `HEAD`).
    ///
    /// - Untracked: working-tree bytes only (`old` is `None`).
    /// - Staged: `HEAD` vs index (`:` path).
    /// - Unstaged: index (falling back to `HEAD`) vs working tree.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] when reading the working-tree file fails.
    pub fn image_diff_bytes(
        &self,
        rel_path: &str,
        staged: bool,
        untracked: bool,
    ) -> Result<ImageDiffBytes, GitError> {
        if untracked {
            let full = self.root.join(rel_path);
            let new = fs::read(&full).ok();
            return Ok(ImageDiffBytes { old: None, new });
        }

        if staged {
            let old = self.show_blob_bytes(&format!("HEAD:{rel_path}"))?;
            let new = self.show_blob_bytes(&format!(":{rel_path}"))?;
            return Ok(ImageDiffBytes { old, new });
        }

        let old = match self.show_blob_bytes(&format!(":{rel_path}"))? {
            Some(bytes) => Some(bytes),
            None => self.show_blob_bytes(&format!("HEAD:{rel_path}"))?,
        };
        let full = self.root.join(rel_path);
        let new = if full.is_file() {
            Some(fs::read(&full)?)
        } else {
            None
        };
        Ok(ImageDiffBytes { old, new })
    }

    /// Stages a single file path.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git add` fails.
    pub fn stage_file(&self, rel_path: &str) -> Result<(), GitError> {
        self.run_git(&["add", "--", &literal_pathspec(rel_path)])?;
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
        let pathspec = literal_pathspec(rel_path);
        if self
            .run_git(&["restore", "--staged", "--", &pathspec])
            .is_err()
        {
            // Unborn repository (no HEAD yet): fall back to removing from index.
            self.run_git(&["rm", "--cached", "--", &pathspec])?;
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
        let pathspec = literal_pathspec(rel_path);
        if untracked {
            self.run_git(&["clean", "-fd", "--", &pathspec])?;
        } else {
            self.run_git(&["restore", "--worktree", "--", &pathspec])?;
        }
        Ok(())
    }

    /// Discards all unstaged working-tree edits and removes untracked files.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if restoring tracked files or cleaning untracked files fails.
    pub fn discard_all(&self) -> Result<(), GitError> {
        self.run_git(&["restore", "--worktree", "--", "."])?;
        self.run_git(&["clean", "-fd"])?;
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
        self.apply_hunk_encoded(rel_path, hunk, mode, |body| Ok(body.as_bytes().to_vec()))
    }

    /// Like [`Self::apply_hunk`], but `encode_body` turns the hunk's lines back into the file's
    /// encoding (the hunk was decoded from it for display). Headers stay UTF-8.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if the hunk is empty, `encode_body` fails, or `git apply` rejects the
    /// patch.
    pub fn apply_hunk_encoded(
        &self,
        rel_path: &str,
        hunk: &DiffHunk,
        mode: HunkApplyMode,
        encode_body: impl FnOnce(&str) -> std::io::Result<Vec<u8>>,
    ) -> Result<(), GitError> {
        ensure_hunk_body(hunk)?;
        let mut patch = single_hunk_patch_header(rel_path, hunk).into_bytes();
        patch.extend(encode_body(hunk.body.trim_end_matches('\n'))?);
        patch.push(b'\n');
        let args: &[&str] = match mode {
            HunkApplyMode::Stage => &["apply", "--cached", "--whitespace=nowarn", "-"],
            HunkApplyMode::Unstage => &["apply", "-R", "--cached", "--whitespace=nowarn", "-"],
            HunkApplyMode::Discard => &["apply", "-R", "--whitespace=nowarn", "-"],
        };
        self.run_git_stdin(args, &patch)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
