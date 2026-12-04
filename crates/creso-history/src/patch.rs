//! Git-style unified patches for showing a recorded version against another text.

use std::fmt::Write as _;

use similar::TextDiff;

/// Builds a `diff --git` patch from `old` to `new` (`None` meaning the file does not exist).
/// Returns an empty string when both sides are identical.
pub fn unified_patch(rel_path: &str, old: Option<&str>, new: Option<&str>) -> String {
    if old == new {
        return String::new();
    }
    let mut patch = format!("diff --git a/{rel_path} b/{rel_path}\n");
    if old.is_none() {
        patch.push_str("new file mode 100644\n");
    }
    if new.is_none() {
        patch.push_str("deleted file mode 100644\n");
    }
    let old_header = old.map_or_else(|| String::from("/dev/null"), |_| format!("a/{rel_path}"));
    let new_header = new.map_or_else(|| String::from("/dev/null"), |_| format!("b/{rel_path}"));
    let _ = writeln!(patch, "--- {old_header}\n+++ {new_header}");
    let diff = TextDiff::from_lines(old.unwrap_or(""), new.unwrap_or(""));
    let hunks = diff.unified_diff().context_radius(3).to_string();
    patch.push_str(&hunks);
    patch
}

#[cfg(test)]
mod tests {
    use super::unified_patch;

    #[test]
    fn builds_git_style_patches() {
        assert_eq!(unified_patch("a.txt", Some("x\n"), Some("x\n")), "");
        let patch = unified_patch("a.txt", Some("a\nb\n"), Some("a\nc\n"));
        assert!(patch.starts_with("diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@"));
        assert!(patch.contains("-b\n+c\n"));
        let created = unified_patch("n.txt", None, Some("new\n"));
        assert!(created.contains("new file mode 100644\n--- /dev/null\n+++ b/n.txt\n"));
        let deleted = unified_patch("d.txt", Some("old\n"), None);
        assert!(deleted.contains("--- a/d.txt\n+++ /dev/null\n"));
    }
}
