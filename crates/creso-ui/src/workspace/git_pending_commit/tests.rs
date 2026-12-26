use std::path::Path;

use super::{PendingCommits, WAITING_TO_COMMIT, panel_status};
use crate::git_panel::GitOperationStatus;

#[test]
fn duplicate_submission_for_same_repo_is_rejected() {
    let mut pending = PendingCommits::default();
    let root = Path::new("/repo");
    assert!(pending.try_begin(root, 0));
    assert!(!pending.try_begin(root, 0));
    assert!(pending.is_pending(root, 0));
}

#[test]
fn submodules_are_independent() {
    let mut pending = PendingCommits::default();
    assert!(pending.try_begin(Path::new("/repo"), 0));
    assert!(pending.try_begin(Path::new("/repo/sub"), 0));
    pending.finish(Path::new("/repo/sub"), 0);
    assert!(pending.is_pending(Path::new("/repo"), 0));
    assert!(!pending.is_pending(Path::new("/repo/sub"), 0));
}

#[test]
fn finish_allows_retry_after_failure_or_success() {
    let mut pending = PendingCommits::default();
    let root = Path::new("/repo");
    assert!(pending.try_begin(root, 3));
    pending.finish(root, 3);
    assert!(!pending.is_pending(root, 3));
    assert!(pending.try_begin(root, 3));
}

#[test]
fn queue_reset_makes_old_commit_stale() {
    let mut pending = PendingCommits::default();
    let root = Path::new("/repo");
    assert!(pending.try_begin(root, 1));
    // The queue was cleared (generation bumped) before the job ran.
    assert!(!pending.is_pending(root, 2));
    assert!(pending.try_begin(root, 2));
    // The old job's late completion must not clear the new commit.
    pending.finish(root, 1);
    assert!(pending.is_pending(root, 2));
}

#[test]
fn clear_forgets_everything() {
    let mut pending = PendingCommits::default();
    assert!(pending.try_begin(Path::new("/repo"), 0));
    pending.clear();
    assert!(!pending.is_pending(Path::new("/repo"), 0));
}

#[test]
fn delayed_commit_shows_busy_until_running() {
    // Idle repository with a queued commit: busy with the commit notice.
    let queued = panel_status(None, true);
    assert_eq!(
        queued,
        Some(GitOperationStatus::Queued(WAITING_TO_COMMIT.text()))
    );
    assert!(queued.as_ref().is_some_and(GitOperationStatus::is_busy));

    // A generic queue notice or a finished status is replaced while the commit waits.
    let waiting = GitOperationStatus::Queued("Waiting for Git…");
    assert_eq!(
        panel_status(Some(&waiting), true),
        Some(GitOperationStatus::Queued(WAITING_TO_COMMIT.text()))
    );
    let finished = GitOperationStatus::Finished("Fetched".to_owned());
    assert_eq!(
        panel_status(Some(&finished), true),
        Some(GitOperationStatus::Queued(WAITING_TO_COMMIT.text()))
    );

    // Running work keeps its own progress text.
    let running = GitOperationStatus::running_local("Creating commit…");
    assert_eq!(panel_status(Some(&running), true), Some(running.clone()));

    // Without a pending commit the status passes through unchanged.
    assert_eq!(panel_status(Some(&finished), false), Some(finished));
    assert_eq!(panel_status(None, false), None);
}
