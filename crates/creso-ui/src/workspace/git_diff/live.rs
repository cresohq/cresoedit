//! Live diff pane helpers without UI state: content fingerprints, refresh decisions, and how
//! diff bytes are decoded for files that are not UTF-8.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;

use creso_core::{DecodeError, DecodedText, TextEncoding};
use creso_git::{DiffHunk, GitError, GitErrorCode, GitRepo, HunkApplyMode, ImageDiffBytes};

use super::super::git_image_diff::image_diff_content_fingerprint;
use crate::git_panel::ActiveDiffView;

/// Fingerprint of the patch shown in the live diff pane.
pub(crate) fn live_diff_content_fingerprint(content: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    hasher.finish()
}

/// Recomputed working-tree / index content for an open live diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LiveDiffRecompute {
    /// Git or the file could not be read, for this reason: keep the current pane.
    Unavailable(String),
    /// Path no longer differs.
    Gone,
    /// Fresh unified diff patch for staged/unstaged/untracked views.
    Patch(String),
    /// Fresh before/after raster image bytes.
    Image(ImageDiffBytes),
}

/// How the open live diff should react to a recompute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LiveDiffApply {
    Keep,
    Close,
    Replace,
}

/// Decides whether a live (non-commit) diff pane should update after a recompute.
pub(crate) fn live_diff_apply_decision(
    current_fingerprint: u64,
    source: &LiveDiffRecompute,
) -> LiveDiffApply {
    match source {
        LiveDiffRecompute::Unavailable(_) => LiveDiffApply::Keep,
        LiveDiffRecompute::Gone => LiveDiffApply::Close,
        LiveDiffRecompute::Patch(content) => {
            if live_diff_content_fingerprint(content) == current_fingerprint {
                LiveDiffApply::Keep
            } else {
                LiveDiffApply::Replace
            }
        }
        LiveDiffRecompute::Image(bytes) => {
            if bytes.is_empty() || bytes.sides_equal() {
                LiveDiffApply::Close
            } else if image_diff_content_fingerprint(bytes) == current_fingerprint {
                LiveDiffApply::Keep
            } else {
                LiveDiffApply::Replace
            }
        }
    }
}

/// Remembers in `failed` whether the shown diff could not be refreshed. Returns the reason to
/// tell the user: only for the first of several failures in a row, since every change on disk
/// starts a refresh.
pub(super) fn new_refresh_failure<'a>(
    failed: &mut bool,
    source: &'a LiveDiffRecompute,
) -> Option<&'a str> {
    let LiveDiffRecompute::Unavailable(reason) = source else {
        *failed = false;
        return None;
    };
    (!std::mem::replace(failed, true)).then_some(reason.as_str())
}

/// Identity of the live (non-commit) diff currently open in the center pane.
#[derive(Debug, Clone, Copy)]
pub(super) struct LiveDiffTarget<'a> {
    pub(super) repo_root: &'a Path,
    pub(super) rel_path: &'a str,
    pub(super) staged: bool,
    pub(super) untracked: bool,
}

/// Whether an [`ActiveDiffView`] still refers to the same live pane target.
pub(super) fn same_live_diff_target(diff: &ActiveDiffView, target: LiveDiffTarget<'_>) -> bool {
    diff.commit_rev.is_none()
        && diff.repo_root == target.repo_root
        && diff.rel_path == target.rel_path
        && diff.staged == target.staged
        && diff.untracked == target.untracked
}

/// Decodes Git's diff output (or an untracked file's content) for the diff pane: in `known`,
/// the open tab's encoding, or in the detected one. `None` for an untracked binary file.
///
/// Git prints UTF-16 files as binary, so its output is never UTF-16 even when the tab is.
pub(super) fn decode_diff_bytes(
    bytes: &[u8],
    untracked: bool,
    known: Option<TextEncoding>,
) -> Option<DecodedText> {
    if untracked {
        return known.map_or_else(
            || TextEncoding::detect_and_decode(bytes.to_vec()).ok(),
            |encoding| Some(TextEncoding::decode_for_display(bytes, Some(encoding))),
        );
    }
    let known = known.filter(|encoding| !encoding.is_utf16());
    Some(TextEncoding::decode_for_display(bytes, known))
}

/// Diffs `rel_path` and decodes the patch with [`decode_diff_bytes`], so files that are not
/// UTF-8 show their own characters. Returns the patch and the encoding it was decoded in.
pub(super) fn decoded_diff(
    repo: &GitRepo,
    rel_path: &str,
    staged: bool,
    untracked: bool,
    known: Option<TextEncoding>,
) -> Result<(String, TextEncoding), GitError> {
    let mut encoding = TextEncoding::Utf8;
    let mut binary = false;
    let patch = repo.diff_file_with(rel_path, staged, untracked, |bytes| {
        decode_diff_bytes(bytes, untracked, known).map_or_else(
            || {
                binary = true;
                String::new()
            },
            |decoded| {
                encoding = decoded.encoding;
                decoded.text
            },
        )
    })?;
    if binary {
        return Err(GitError::custom(
            "diff",
            DecodeError::Binary.to_string(),
            GitErrorCode::Unknown,
        ));
    }
    Ok((patch, encoding))
}

/// Applies a hunk shown in `encoding`, writing its lines back in that encoding.
pub(super) fn apply_hunk_in(
    repo: &GitRepo,
    rel_path: &str,
    hunk: &DiffHunk,
    mode: HunkApplyMode,
    encoding: TextEncoding,
) -> Result<(), GitError> {
    repo.apply_hunk_encoded(rel_path, hunk, mode, |body| {
        encoding
            .encode_fragment(body)
            .map(std::borrow::Cow::into_owned)
            .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))
    })
}

#[cfg(test)]
mod tests;
