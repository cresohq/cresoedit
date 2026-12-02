use creso_git::BranchInfo;

use super::branch_tracking_label;

fn branch(
    upstream: Option<&str>,
    upstream_gone: bool,
    ahead: u32,
    behind: u32,
    is_remote: bool,
) -> BranchInfo {
    BranchInfo {
        name: String::from("feature"),
        is_current: false,
        is_remote,
        upstream: upstream.map(str::to_owned),
        upstream_gone,
        ahead,
        behind,
        last_commit_subject: String::from("subject"),
    }
}

#[test]
fn tracking_label_for_synced_upstream() {
    assert_eq!(
        branch_tracking_label(&branch(Some("origin/main"), false, 0, 0, false)),
        "origin/main · synced"
    );
}

#[test]
fn tracking_label_for_ahead_behind_and_gone() {
    assert_eq!(
        branch_tracking_label(&branch(Some("origin/main"), false, 2, 3, false)),
        "origin/main · ↑2 ↓3"
    );
    assert_eq!(
        branch_tracking_label(&branch(Some("origin/main"), true, 1, 0, false)),
        "origin/main · gone"
    );
}

#[test]
fn tracking_label_without_upstream() {
    assert_eq!(
        branch_tracking_label(&branch(None, false, 0, 0, false)),
        "No upstream"
    );
    assert_eq!(
        branch_tracking_label(&branch(None, false, 0, 0, true)),
        "Remote"
    );
}
