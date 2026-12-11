//! Unified-diff hunk parsing and single-hunk patch reconstruction for partial staging.

use crate::GitError;

/// One `@@` hunk extracted from a unified diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffHunk {
    /// 1-based start line in the old (left / HEAD) file.
    pub old_start: u32,
    /// Number of lines spanned in the old file (`0` for pure additions).
    pub old_count: u32,
    /// 1-based start line in the new (right / worktree) file.
    pub new_start: u32,
    /// Number of lines spanned in the new file (`0` for pure deletions).
    pub new_count: u32,
    /// Original `@@ … @@` header line (without trailing newline).
    pub header: String,
    /// Hunk body lines including leading ` ` / `+` / `-` (joined with `\n`, trailing `\n`).
    pub body: String,
}

impl DiffHunk {
    /// Inclusive old-file line range covered by this hunk (`None` when `old_count == 0`).
    pub const fn old_line_span(&self) -> Option<(u32, u32)> {
        if self.old_count == 0 {
            None
        } else {
            Some((self.old_start, self.old_start + self.old_count - 1))
        }
    }

    /// Inclusive new-file line range covered by this hunk (`None` when `new_count == 0`).
    pub const fn new_line_span(&self) -> Option<(u32, u32)> {
        if self.new_count == 0 {
            None
        } else {
            Some((self.new_start, self.new_start + self.new_count - 1))
        }
    }

    /// `true` when `line` (1-based) on the new side intersects this hunk.
    pub fn contains_new_line(&self, line: u32) -> bool {
        self.new_line_span()
            .is_some_and(|(start, end)| (start..=end).contains(&line))
            || (self.new_count == 0 && line == self.new_start)
    }

    /// `true` when `line` (1-based) on the old side intersects this hunk.
    pub fn contains_old_line(&self, line: u32) -> bool {
        self.old_line_span()
            .is_some_and(|(start, end)| (start..=end).contains(&line))
            || (self.old_count == 0 && line == self.old_start)
    }
}

/// How a single hunk should be applied to the index / worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HunkApplyMode {
    /// Stage an unstaged hunk (`git apply --cached`).
    Stage,
    /// Unstage a staged hunk (`git apply -R --cached`).
    Unstage,
    /// Discard an unstaged hunk from the worktree (`git apply -R`).
    Discard,
}

/// Parses every `@@` hunk from a unified diff `patch` (file headers are ignored).
pub fn parse_unified_hunks(patch: &str) -> Vec<DiffHunk> {
    let mut hunks = Vec::new();
    // Git terminates patch lines with LF. A preceding CR in a body line belongs to the file.
    let lines: Vec<&str> = patch.split_terminator('\n').collect();
    let mut i = 0;
    while let Some(&line) = lines.get(i) {
        if !line.starts_with("@@") {
            i += 1;
            continue;
        }
        let line = line.strip_suffix('\r').unwrap_or(line);
        let Some((old_start, old_count, new_start, new_count)) = parse_hunk_header(line) else {
            i += 1;
            continue;
        };
        i += 1;
        let mut body = String::new();
        while let Some(&body_line) = lines.get(i) {
            if body_line.starts_with("@@") || body_line.starts_with("diff --git") {
                break;
            }
            if body_line.starts_with(' ')
                || body_line.starts_with('+')
                || body_line.starts_with('-')
                || body_line.starts_with('\\')
            {
                body.push_str(body_line);
                body.push('\n');
                i += 1;
            } else {
                break;
            }
        }
        hunks.push(DiffHunk {
            old_start,
            old_count,
            new_start,
            new_count,
            header: line.to_owned(),
            body,
        });
    }
    hunks
}

/// Builds a minimal unified patch containing only `hunk` for `rel_path`.
pub fn build_single_hunk_patch(rel_path: &str, hunk: &DiffHunk) -> String {
    let body = hunk.body.trim_end_matches('\n');
    format!("{}{body}\n", single_hunk_patch_header(rel_path, hunk))
}

/// The file headers and `@@` line of [`build_single_hunk_patch`], up to the hunk's body.
pub(crate) fn single_hunk_patch_header(rel_path: &str, hunk: &DiffHunk) -> String {
    format!(
        "diff --git a/{rel_path} b/{rel_path}\n--- a/{rel_path}\n+++ b/{rel_path}\n{}\n",
        hunk.header
    )
}

fn parse_hunk_header(header: &str) -> Option<(u32, u32, u32, u32)> {
    // @@ -old_start,old_count +new_start,new_count @@ optional context
    let rest = header.strip_prefix("@@")?;
    let rest = rest.trim_start();
    let (ranges, _) = rest.split_once("@@")?;
    let mut parts = ranges.split_whitespace();
    let old = parts.next()?.strip_prefix('-')?;
    let new = parts.next()?.strip_prefix('+')?;
    let (old_start, old_count) = parse_range(old)?;
    let (new_start, new_count) = parse_range(new)?;
    Some((old_start, old_count, new_start, new_count))
}

fn parse_range(raw: &str) -> Option<(u32, u32)> {
    if let Some((start, count)) = raw.split_once(',') {
        Some((start.parse().ok()?, count.parse().ok()?))
    } else {
        // Git omits `,1` for a single-line side.
        Some((raw.parse().ok()?, 1))
    }
}

/// Finds the first hunk intersecting a 1-based line on the given side.
pub fn find_hunk_for_line(hunks: &[DiffHunk], on_new_side: bool, line: u32) -> Option<&DiffHunk> {
    hunks.iter().find(|hunk| {
        if on_new_side {
            hunk.contains_new_line(line)
        } else {
            hunk.contains_old_line(line)
        }
    })
}

/// Validates that a reconstructed single-hunk patch is non-empty.
///
/// # Errors
///
/// Returns [`GitError::CommandFailed`] when the hunk body is empty.
pub fn ensure_hunk_body(hunk: &DiffHunk) -> Result<(), GitError> {
    if hunk.body.trim().is_empty() {
        return Err(GitError::custom(
            "apply",
            "hunk body is empty",
            crate::GitErrorCode::Unknown,
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::{build_single_hunk_patch, find_hunk_for_line, parse_unified_hunks};

    #[test]
    fn parses_multiple_hunks_and_ranges() -> Result<(), Box<dyn Error>> {
        let patch = "\
diff --git a/app.rs b/app.rs
--- a/app.rs
+++ b/app.rs
@@ -1,3 +1,4 @@
 fn main() {
-    println!(\"v1\");
+    println!(\"v2\");
+    let ok = true;
 }
@@ -10,1 +11,2 @@
 keep
+added
";
        let hunks = parse_unified_hunks(patch);
        assert_eq!(hunks.len(), 2);
        let first = hunks.first().ok_or("expected first hunk")?;
        assert_eq!(first.old_start, 1);
        assert_eq!(first.old_count, 3);
        assert_eq!(first.new_start, 1);
        assert_eq!(first.new_count, 4);
        assert!(first.body.contains("-    println!(\"v1\");"));
        assert!(find_hunk_for_line(&hunks, true, 2).is_some());
        let patch_one = build_single_hunk_patch("app.rs", first);
        assert!(patch_one.contains("@@ -1,3 +1,4 @@"));
        assert!(patch_one.contains("diff --git a/app.rs b/app.rs"));
        Ok(())
    }

    #[test]
    fn removes_carriage_return_from_the_header_and_preserves_it_in_the_body() {
        let patch = "@@ -1 +1 @@ heading\r\n-old\r\n+new\r\n";
        let hunks = parse_unified_hunks(patch);
        assert_eq!(hunks.len(), 1);
        assert_eq!(
            hunks.first().map(|hunk| hunk.header.as_str()),
            Some("@@ -1 +1 @@ heading")
        );
        assert_eq!(
            hunks.first().map(|hunk| hunk.body.as_str()),
            Some("-old\r\n+new\r\n")
        );
    }
}
