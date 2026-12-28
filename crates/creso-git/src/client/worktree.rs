use super::{GitRepo, literal_pathspec};
use std::fmt::Write as _;
use std::path::{Component, Path};

use crate::GitError;
use crate::hunks::{
    DiffHunk, HunkApplyMode, ensure_hunk_body, parse_unified_hunks, single_hunk_patch_header,
};
use crate::parser::build_untracked_unified_patch;
use crate::types::ImageDiffBytes;

/// Most literal pathspecs passed to one `git add` / `git restore` call.
const MAX_PATHSPECS_PER_CALL: usize = 512;
/// Most pathspec bytes passed to one call, well below the platform argument limits.
const MAX_PATHSPEC_BYTES: usize = 64 * 1024;

/// Turns `rel_paths` into literal pathspecs split into chunks of at most `max_count` entries and
/// about `max_bytes` bytes each (a single longer path still gets its own chunk).
fn pathspec_chunks<S: AsRef<str>>(
    rel_paths: &[S],
    max_count: usize,
    max_bytes: usize,
) -> Vec<Vec<String>> {
    let mut chunks: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut current_bytes = 0usize;
    for rel_path in rel_paths {
        let pathspec = literal_pathspec(rel_path.as_ref());
        let len = pathspec.len().saturating_add(1);
        if !current.is_empty()
            && (current.len() >= max_count.max(1) || current_bytes.saturating_add(len) > max_bytes)
        {
            chunks.push(std::mem::take(&mut current));
            current_bytes = 0;
        }
        current_bytes = current_bytes.saturating_add(len);
        current.push(pathspec);
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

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
    /// Returns a unified diff patch for `rel_path` (staged, unstaged, or untracked). `decode` turns
    /// Git's raw diff output (or an untracked file's raw content) into text, so files that are not
    /// UTF-8 show their own characters.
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
            let content = decode(&super::remote::read_file(&full)?);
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
        let mut command = super::new_git_command();
        command.arg("-C").arg(&self.root).args(["show", spec]);
        let output = super::git_output(command)?;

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
            let new = working_tree_bytes(&self.root.join(rel_path))?;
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
        let new = working_tree_bytes(&self.root.join(rel_path))?;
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

    /// Stages several literal repository-relative paths with as few `git add` calls as possible.
    ///
    /// Paths go to one `git add -- <paths…>` invocation (split into chunks only for very long
    /// lists), so `.git/index` is rewritten once per chunk instead of once per file.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if a `git add` call fails.
    pub fn stage_files<S: AsRef<str>>(&self, rel_paths: &[S]) -> Result<(), GitError> {
        for chunk in pathspec_chunks(rel_paths, MAX_PATHSPECS_PER_CALL, MAX_PATHSPEC_BYTES) {
            let mut args = Vec::with_capacity(chunk.len().saturating_add(2));
            args.extend(["add", "--"]);
            args.extend(chunk.iter().map(String::as_str));
            self.run_git(&args)?;
        }
        Ok(())
    }

    /// Unstages a single file path without discarding working-tree edits.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git restore --staged` / `git rm --cached` fails.
    pub fn unstage_file(&self, rel_path: &str) -> Result<(), GitError> {
        self.unstage_files(&[rel_path])
    }

    /// Unstages one or more literal repository-relative paths together without discarding
    /// working-tree edits.
    ///
    /// Same as [`Self::unstage_files`]; kept for callers that restore both sides of a rename.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git restore --staged` / `git rm --cached` fails.
    pub fn unstage_paths<S: AsRef<str>>(&self, rel_paths: &[S]) -> Result<(), GitError> {
        self.unstage_files(rel_paths)
    }

    /// Unstages one or more literal repository-relative paths with as few Git calls as possible,
    /// without discarding working-tree edits.
    ///
    /// Paths go to one `git restore --staged -- <paths…>` invocation (split into chunks only for
    /// very long lists). Passing both the destination and source paths of a staged rename
    /// restores both index entries together, leaving unrelated staged changes untouched. In a
    /// repository without commits (unborn `HEAD`), it falls back to `git rm --cached`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git restore --staged` / `git rm --cached` fails.
    pub fn unstage_files<S: AsRef<str>>(&self, rel_paths: &[S]) -> Result<(), GitError> {
        let mut unborn = None;
        for chunk in pathspec_chunks(rel_paths, MAX_PATHSPECS_PER_CALL, MAX_PATHSPEC_BYTES) {
            let mut restore_args = Vec::with_capacity(chunk.len().saturating_add(3));
            restore_args.extend(["restore", "--staged", "--"]);
            restore_args.extend(chunk.iter().map(String::as_str));
            if let Err(err) = self.run_git(&restore_args) {
                if !*unborn.get_or_insert_with(|| !self.rev_exists("HEAD")) {
                    return Err(err);
                }
                // Unborn repository (no HEAD yet): fall back to removing from index.
                let mut rm_args = Vec::with_capacity(chunk.len().saturating_add(3));
                rm_args.extend(["rm", "--cached", "--"]);
                rm_args.extend(chunk.iter().map(String::as_str));
                self.run_git(&rm_args)?;
            }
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

    /// Parses hunks from a unified `patch` for `rel_path` (file headers are ignored).
    pub fn parse_diff_hunks(patch: &str) -> Vec<DiffHunk> {
        parse_unified_hunks(patch)
    }

    /// Applies a single hunk via `git apply` according to `mode`. `encode_body` turns the hunk's
    /// lines back into the file's encoding (the hunk was decoded from it for display). Headers stay
    /// UTF-8.
    ///
    /// The one hunk of a created or deleted file applies to the file itself: its lines alone would
    /// leave an empty file behind.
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
        if self.hunk_is_whole_file(rel_path, hunk, mode)? {
            return match mode {
                HunkApplyMode::Stage => self.stage_file(rel_path),
                HunkApplyMode::Unstage => self.unstage_file(rel_path),
                HunkApplyMode::Discard => self.discard_file(rel_path, false),
            };
        }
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

    /// Whether `hunk` deletes the file, or unstages a file `HEAD` does not have. A hunk that
    /// empties a file, or fills an empty one, looks the same but is an ordinary edit.
    fn hunk_is_whole_file(
        &self,
        rel_path: &str,
        hunk: &DiffHunk,
        mode: HunkApplyMode,
    ) -> Result<bool, GitError> {
        let removes_every_line = hunk.new_count == 0 && hunk.new_start == 0;
        let adds_every_line = hunk.old_count == 0 && hunk.old_start == 0;
        match mode {
            HunkApplyMode::Stage | HunkApplyMode::Discard => Ok(removes_every_line
                && !self
                    .run_git(&["ls-files", "--deleted", "--", &literal_pathspec(rel_path)])?
                    .is_empty()),
            HunkApplyMode::Unstage => Ok(removes_every_line
                && self.show_blob_bytes(&format!(":{rel_path}"))?.is_none()
                || adds_every_line && self.head_file_bytes(rel_path)?.is_none()),
        }
    }
}

/// The bytes of a working-tree file, or `None` when there is no such file.
fn working_tree_bytes(path: &Path) -> Result<Option<Vec<u8>>, GitError> {
    match super::remote::read_file(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(_) if !super::remote::exists(path) || path.is_dir() => Ok(None),
        Err(err) => Err(err.into()),
    }
}

#[cfg(test)]
mod tests;
