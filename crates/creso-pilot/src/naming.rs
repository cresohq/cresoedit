//! Branch and worktree names for an issue.

use std::path::{Path, PathBuf};

/// Longest slug taken from the issue title.
const MAX_SLUG_CHARS: usize = 40;

/// `pilot/<number>-<slug-of-title>`.
pub fn issue_branch_name(number: u64, title: &str) -> String {
    let mut slug = String::new();
    for ch in title.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
        if slug.len() >= MAX_SLUG_CHARS {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        format!("pilot/{number}")
    } else {
        format!("pilot/{number}-{slug}")
    }
}

/// Worktree folder for an issue inside the Pilot's per-project folder (outside the project).
pub fn worktree_path(worktrees_dir: &Path, number: u64) -> PathBuf {
    worktrees_dir.join(format!("issue-{number}"))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{issue_branch_name, worktree_path};

    #[test]
    fn slugifies_titles() {
        assert_eq!(
            issue_branch_name(12, "Add *dark* mode — now!"),
            "pilot/12-add-dark-mode-now"
        );
        assert_eq!(issue_branch_name(3, "???"), "pilot/3");
        let long = issue_branch_name(1, &"word ".repeat(30));
        assert!(long.len() <= "pilot/1-".len() + 40);
        assert!(!long.ends_with('-'));
    }

    #[test]
    fn worktree_lives_under_the_given_folder() {
        assert_eq!(
            worktree_path(Path::new("/data/p"), 7),
            Path::new("/data/p/issue-7")
        );
    }
}
