use std::path::{Path, PathBuf};

use super::{ActiveDiffKey, ai_loading_for, root_repo_title};
use crate::git_panel::{AiCommitGenState, ChangeBucket};

fn change_diff(staged: bool, untracked: bool, is_conflict: bool) -> ActiveDiffKey {
    ActiveDiffKey {
        repo_root: PathBuf::from("/repo"),
        rel_path: "src/lib.rs".to_owned(),
        staged,
        untracked,
        is_conflict,
        commit_rev: None,
    }
}

#[test]
fn a_change_diff_accents_only_its_own_bucket() {
    let root = Path::new("/repo");
    let unstaged = change_diff(false, false, false);
    assert!(unstaged.shows_change(root, "src/lib.rs", ChangeBucket::Unstaged));
    assert!(!unstaged.shows_change(root, "src/lib.rs", ChangeBucket::Staged));
    assert!(!unstaged.shows_change(root, "src/lib.rs", ChangeBucket::Untracked));
    assert!(!unstaged.shows_change(root, "src/lib.rs", ChangeBucket::Conflicted));

    let staged = change_diff(true, false, false);
    assert!(staged.shows_change(root, "src/lib.rs", ChangeBucket::Staged));
    assert!(!staged.shows_change(root, "src/lib.rs", ChangeBucket::Unstaged));

    let untracked = change_diff(false, true, false);
    assert!(untracked.shows_change(root, "src/lib.rs", ChangeBucket::Untracked));
    assert!(!untracked.shows_change(root, "src/lib.rs", ChangeBucket::Unstaged));
}

#[test]
fn a_conflict_diff_ignores_the_staged_flags() {
    let root = Path::new("/repo");
    let conflict = change_diff(true, false, true);
    assert!(conflict.shows_change(root, "src/lib.rs", ChangeBucket::Conflicted));
    assert!(!conflict.shows_change(root, "src/lib.rs", ChangeBucket::Staged));
}

#[test]
fn a_change_diff_needs_the_same_repository_and_path() {
    let diff = change_diff(false, false, false);
    assert!(!diff.shows_change(Path::new("/other"), "src/lib.rs", ChangeBucket::Unstaged));
    assert!(!diff.shows_change(Path::new("/repo"), "src/main.rs", ChangeBucket::Unstaged));
}

#[test]
fn a_commit_diff_accents_its_commit_and_no_change_row() {
    let root = Path::new("/repo");
    let diff = ActiveDiffKey {
        commit_rev: Some("abc123".to_owned()),
        ..change_diff(false, false, false)
    };
    assert!(diff.shows_commit(root, "abc123"));
    assert!(!diff.shows_commit(root, "def456"));
    assert!(!diff.shows_commit(Path::new("/other"), "abc123"));
    assert!(!diff.shows_change(root, "src/lib.rs", ChangeBucket::Unstaged));
    assert!(!change_diff(false, false, false).shows_commit(root, "abc123"));
}

#[test]
fn the_ai_spinner_shows_on_the_targeted_repository() {
    let root = Path::new("/repo");
    let sub = Path::new("/repo/sub");
    assert!(!ai_loading_for(AiCommitGenState::Idle, None, root));
    assert!(ai_loading_for(AiCommitGenState::CollectingDiff, None, root));
    assert!(ai_loading_for(
        AiCommitGenState::CollectingDiff,
        Some(root),
        root
    ));
    assert!(!ai_loading_for(
        AiCommitGenState::CollectingDiff,
        Some(root),
        sub
    ));
}

#[test]
fn the_root_section_is_titled_by_its_folder() {
    assert_eq!(root_repo_title(Path::new("/work/cresoedit")), "cresoedit");
    assert_eq!(root_repo_title(Path::new("/")), "Repository");
}
