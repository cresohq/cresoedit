//! Splitting a multi-file unified diff (`gh pr diff`) into per-file patches.

mod names;
#[cfg(test)]
mod tests;

use names::{header_new_path, line_path};

/// One file's section of a unified diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePatch {
    /// New path (old path for deletions).
    pub path: String,
    /// The `diff --git` section including headers and hunks.
    pub patch: String,
}

/// Where a file's path came from; a higher source replaces a lower one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum PathSource {
    None,
    /// `diff --git a/<old> b/<new>` (ambiguous when names contain ` b/`).
    Header,
    /// `--- a/<old>` (the only name of a deleted file).
    OldLine,
    /// `rename to <new>` / `copy to <new>` (renames without content changes have no `+++`).
    RenameTo,
    /// `+++ b/<new>`.
    NewLine,
}

/// Splits `diff --git` sections and names each by its target path.
///
/// Names Git quotes C-style (non-ASCII bytes, quotes, tabs, backslashes) are
/// unquoted, so `"b/\303\244.txt"` becomes `ä.txt`.
pub fn split_patch_by_file(diff: &str) -> Vec<FilePatch> {
    let mut out: Vec<FilePatch> = Vec::new();
    let mut source = PathSource::None;
    let mut in_hunk = false;
    for line in diff.split_inclusive('\n') {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            in_hunk = false;
            let path = header_new_path(rest);
            source = if path.is_some() {
                PathSource::Header
            } else {
                PathSource::None
            };
            out.push(FilePatch {
                path: path.unwrap_or_default(),
                patch: String::new(),
            });
        } else if line.starts_with("@@") {
            in_hunk = true;
        }
        let Some(current) = out.last_mut() else {
            continue;
        };
        // Headers come only before the first hunk; inside hunks such lines are content.
        if !in_hunk
            && let Some((candidate, path)) = header_line_path(line)
            && candidate > source
        {
            current.path = path;
            source = candidate;
        }
        current.patch.push_str(line);
    }
    out
}

/// Reads the path from a `+++`, `rename to`, `copy to`, or `---` header line.
fn header_line_path(line: &str) -> Option<(PathSource, String)> {
    if let Some(rest) = line.strip_prefix("+++ ") {
        return line_path(rest, "b/").map(|path| (PathSource::NewLine, path));
    }
    if let Some(rest) = line
        .strip_prefix("rename to ")
        .or_else(|| line.strip_prefix("copy to "))
    {
        return line_path(rest, "").map(|path| (PathSource::RenameTo, path));
    }
    let rest = line.strip_prefix("--- ")?;
    line_path(rest, "a/").map(|path| (PathSource::OldLine, path))
}
