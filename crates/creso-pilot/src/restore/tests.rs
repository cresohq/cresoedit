use std::path::Path;

use super::{IssueRestore, PilotWorktree, is_issue_branch, plan_issue_restore};
use crate::store::PilotStore;

#[test]
fn recognizes_the_projects_pilot_folders() {
    let store = PilotStore::in_base(Path::new("/data/pilot"), Path::new("/code/app"));
    assert_eq!(
        store.worktree_of(&store.worktrees_dir().join("issue-80")),
        Some(PilotWorktree::Issue(80))
    );
    assert_eq!(
        store.worktree_of(&store.pr_worktrees_dir().join("pr-12")),
        Some(PilotWorktree::PullRequest(12))
    );
}

#[test]
fn ignores_other_folders() {
    let store = PilotStore::in_base(Path::new("/data/pilot"), Path::new("/code/app"));
    let other = PilotStore::in_base(Path::new("/data/pilot"), Path::new("/code/other"));
    assert_eq!(store.worktree_of(Path::new("/code/app")), None);
    assert_eq!(store.worktree_of(&store.worktrees_dir().join("pr-3")), None);
    assert_eq!(
        store.worktree_of(&store.worktrees_dir().join("issue-x")),
        None
    );
    assert_eq!(store.worktree_of(&store.worktrees_dir()), None);
    assert_eq!(
        store.worktree_of(&other.worktrees_dir().join("issue-1")),
        None
    );
}

#[test]
fn matches_only_the_issues_own_branch() {
    assert!(is_issue_branch("pilot/7", 7));
    assert!(is_issue_branch("pilot/7-add-x", 7));
    assert!(!is_issue_branch("pilot/70-add-x", 7));
    assert!(!is_issue_branch("pilot/7x", 7));
    assert!(!is_issue_branch("feature/7-x", 7));
}

#[test]
fn reuses_a_local_issue_branch_first() {
    let plan = plan_issue_restore(
        7,
        "Pilot #7: Add x",
        &["main", "origin/pilot/7-add-x", "pilot/7-add-x"],
        "origin",
        "main",
    );
    assert_eq!(
        plan,
        IssueRestore {
            branch: String::from("pilot/7-add-x"),
            start_point: String::from("pilot/7-add-x"),
            fetch: None,
        }
    );
}

#[test]
fn checks_out_a_pushed_issue_branch() {
    let plan = plan_issue_restore(
        7,
        "Pilot #7: Add x",
        &["main", "origin/main", "origin/pilot/7-old-title"],
        "origin",
        "main",
    );
    assert_eq!(
        plan,
        IssueRestore {
            branch: String::from("pilot/7-old-title"),
            start_point: String::from("origin/pilot/7-old-title"),
            fetch: Some(String::from("pilot/7-old-title")),
        }
    );
}

#[test]
fn starts_a_new_issue_branch_from_the_base() {
    let plan = plan_issue_restore(
        80,
        "Pilot #80: Show agent slash commands",
        &["main", "origin/nightshift", "origin/pilot/8-other"],
        "origin",
        "nightshift",
    );
    assert_eq!(
        plan,
        IssueRestore {
            branch: String::from("pilot/80-show-agent-slash-commands"),
            start_point: String::from("origin/nightshift"),
            fetch: Some(String::from("nightshift")),
        }
    );
}

#[test]
fn renamed_chats_still_get_a_branch() {
    let plan = plan_issue_restore(5, "My notes", &[], "origin", "main");
    assert_eq!(plan.branch, "pilot/5");
    assert_eq!(plan.start_point, "origin/main");
}
