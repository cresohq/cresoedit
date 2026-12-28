//! Branch and worktree names for an issue.

use std::path::{Path, PathBuf};

/// Longest slug taken from an issue title or a routine name.
const MAX_SLUG_CHARS: usize = 40;

/// `text` as lowercase words joined by `-`, cut to [`MAX_SLUG_CHARS`]; empty when no letter or
/// digit is left.
pub(crate) fn slug(text: &str) -> String {
    let mut slug = String::new();
    for ch in text.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
        if slug.len() >= MAX_SLUG_CHARS {
            break;
        }
    }
    slug.trim_matches('-').to_owned()
}

/// `pilot/<number>-<slug-of-title>`.
pub fn issue_branch_name(number: u64, title: &str) -> String {
    let slug = slug(title);
    if slug.is_empty() {
        format!("pilot/{number}")
    } else {
        format!("pilot/{number}-{slug}")
    }
}

/// Title of the chat an issue run starts (`Pilot #<number>: <issue title>`).
pub fn chat_title(number: u64, title: &str) -> String {
    format!("Pilot #{number}: {title}")
}

/// Issue title from a [`chat_title`] of issue `number`; `None` once the chat was renamed.
pub fn title_from_chat(chat_title: &str, number: u64) -> Option<&str> {
    chat_title.strip_prefix(&format!("Pilot #{number}: "))
}

/// Worktree folder for an issue inside the Pilot's per-project folder (outside the project).
pub fn worktree_path(worktrees_dir: &Path, number: u64) -> PathBuf {
    worktrees_dir.join(format!("issue-{number}"))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{chat_title, issue_branch_name, title_from_chat, worktree_path};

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
    fn chat_titles_round_trip() {
        let title = chat_title(80, "Show: slash commands");
        assert_eq!(title, "Pilot #80: Show: slash commands");
        assert_eq!(title_from_chat(&title, 80), Some("Show: slash commands"));
        assert_eq!(title_from_chat(&title, 8), None);
        assert_eq!(title_from_chat("Renamed", 80), None);
    }

    #[test]
    fn worktree_lives_under_the_given_folder() {
        assert_eq!(
            worktree_path(Path::new("/data/p"), 7),
            Path::new("/data/p/issue-7")
        );
    }
}
