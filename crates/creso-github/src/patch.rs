//! Splitting a multi-file unified diff (`gh pr diff`) into per-file patches.

/// One file's section of a unified diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePatch {
    /// New path (old path for deletions).
    pub path: String,
    /// The `diff --git` section including headers and hunks.
    pub patch: String,
}

/// Splits `diff --git` sections and names each by its target path.
pub fn split_patch_by_file(diff: &str) -> Vec<FilePatch> {
    let mut out: Vec<FilePatch> = Vec::new();
    let mut in_hunk = false;
    for line in diff.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            in_hunk = false;
            out.push(FilePatch {
                path: path_from_header(line).unwrap_or_default(),
                patch: String::new(),
            });
        } else if line.starts_with("@@") {
            in_hunk = true;
        }
        if let Some(current) = out.last_mut() {
            // `---`/`+++` are headers only before the first hunk; inside hunks they are content.
            let header_path = if in_hunk {
                None
            } else {
                line.strip_prefix("+++ b/").or_else(|| {
                    line.strip_prefix("--- a/")
                        .filter(|_| current.path.is_empty())
                })
            };
            if let Some(path) = header_path {
                path.trim_end().clone_into(&mut current.path);
            }
            current.patch.push_str(line);
        }
    }
    out
}

/// Reads `b/<path>` from `diff --git a/<path> b/<path>` (paths without spaces).
fn path_from_header(line: &str) -> Option<String> {
    let rest = line.trim_end().strip_prefix("diff --git ")?;
    let (_, b) = rest.split_once(" b/")?;
    Some(b.to_owned())
}

#[cfg(test)]
mod tests {
    use super::split_patch_by_file;

    #[test]
    fn splits_files_and_keeps_their_hunks() {
        let diff = "diff --git a/src/a.rs b/src/a.rs\nindex 1..2 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1 +1 @@\n-a\n+b\ndiff --git a/old.txt b/old.txt\ndeleted file mode 100644\n--- a/old.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n";
        let files = split_patch_by_file(diff);
        assert_eq!(files.len(), 2);
        assert_eq!(files.first().map(|f| f.path.as_str()), Some("src/a.rs"));
        assert!(files.first().is_some_and(|f| f.patch.contains("+b\n")));
        assert_eq!(files.get(1).map(|f| f.path.as_str()), Some("old.txt"));
        assert!(files.get(1).is_some_and(|f| f.patch.ends_with("-x\n")));
    }

    #[test]
    fn content_lines_that_look_like_headers_are_kept() {
        let diff = "diff --git a/doc.md b/doc.md\n--- a/doc.md\n+++ b/doc.md\n@@ -0,0 +1 @@\n+++ b/other\n";
        let files = split_patch_by_file(diff);
        assert_eq!(files.first().map(|f| f.path.as_str()), Some("doc.md"));
    }

    #[test]
    fn empty_diff_has_no_files() {
        assert_eq!(split_patch_by_file("").len(), 0);
    }
}
