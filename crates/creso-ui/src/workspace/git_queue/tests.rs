use std::collections::BTreeSet;
use std::path::PathBuf;

use super::{GitOpQueue, GitRefreshScope, GitUserJobKind, QueueDispatch};

const EXCL: GitUserJobKind = GitUserJobKind::Exclusive;
const INDEX: GitUserJobKind = GitUserJobKind::Index;

fn status(roots: &[&str]) -> GitRefreshScope {
    GitRefreshScope::Status(roots.iter().map(PathBuf::from).collect::<BTreeSet<_>>())
}

#[test]
fn background_skips_while_busy_and_user_waits_for_background() {
    let mut queue: GitOpQueue<&str> = GitOpQueue::default();

    assert!(queue.try_start_background());
    assert!(queue.is_busy());
    assert!(!queue.is_user_busy());
    // Second background tick is skipped while first is running.
    assert!(!queue.try_start_background());

    // User clicks Sync while a background refresh is running -> queued cleanly.
    assert_eq!(queue.enqueue_user(EXCL, "sync"), QueueDispatch::Idle);
    // Refresh requested during run -> coalesced.
    assert_eq!(queue.request_refresh(GitRefreshScope::Full), None);

    // Background refresh finishes -> queued user Sync dispatches immediately (before refresh).
    let generation = queue.generation();
    assert_eq!(
        queue.finish_active(generation),
        QueueDispatch::RunUser("sync")
    );
    assert!(queue.is_user_busy());

    // User Sync finishes -> coalesced refresh runs once.
    assert_eq!(
        queue.finish_active(generation),
        QueueDispatch::RunRefresh(GitRefreshScope::Full)
    );
    assert!(queue.is_busy());
    assert!(!queue.is_user_busy());

    // Refresh finishes -> idle.
    assert_eq!(queue.finish_active(generation), QueueDispatch::Idle);
    assert!(!queue.is_busy());
}

#[test]
fn multiple_user_jobs_run_fifo() {
    let mut queue: GitOpQueue<&str> = GitOpQueue::default();

    let generation = queue.generation();
    assert_eq!(
        queue.enqueue_user(EXCL, "commit"),
        QueueDispatch::RunUser("commit")
    );
    assert_eq!(queue.enqueue_user(EXCL, "push"), QueueDispatch::Idle);
    assert_eq!(queue.enqueue_user(INDEX, "stage"), QueueDispatch::Idle);

    assert_eq!(
        queue.finish_active(generation),
        QueueDispatch::RunUser("push")
    );
    assert_eq!(
        queue.finish_active(generation),
        QueueDispatch::RunUser("stage")
    );
    assert_eq!(queue.finish_active(generation), QueueDispatch::Idle);
}

#[test]
fn clear_resets_active_and_pending_state() {
    let mut queue: GitOpQueue<&str> = GitOpQueue::default();
    assert_eq!(
        queue.enqueue_user(EXCL, "sync"),
        QueueDispatch::RunUser("sync")
    );
    assert_eq!(queue.enqueue_user(EXCL, "pull"), QueueDispatch::Idle);
    assert_eq!(queue.request_refresh(GitRefreshScope::Full), None);
    assert!(!queue.try_start_remote_fetch());

    queue.clear();
    assert!(!queue.is_busy());
    assert!(queue.try_start_remote_fetch());
    queue.clear();
    assert!(!queue.is_fetching());
    assert!(queue.try_start_background());
}

#[test]
fn stale_completion_after_clear_does_not_free_new_job() {
    let mut queue: GitOpQueue<&str> = GitOpQueue::default();
    let gen_a = queue.generation();
    assert_eq!(queue.enqueue_user(EXCL, "a"), QueueDispatch::RunUser("a"));

    queue.clear();
    let gen_b = queue.generation();
    assert_ne!(gen_a, gen_b);
    assert_eq!(queue.enqueue_user(EXCL, "b"), QueueDispatch::RunUser("b"));

    // Stale completions from job A or an old fetch must not free B's slot.
    assert_eq!(queue.finish_active(gen_a), QueueDispatch::Idle);
    assert_eq!(queue.finish_remote_fetch(gen_a), QueueDispatch::Idle);
    assert!(queue.is_user_busy());
    assert!(!queue.try_start_background());

    // B's own completion frees the queue.
    assert_eq!(queue.finish_active(gen_b), QueueDispatch::Idle);
    assert!(!queue.is_busy());
    assert!(queue.try_start_background());
}

#[test]
fn stage_runs_immediately_during_a_background_network_fetch() {
    let mut queue: GitOpQueue<&str> = GitOpQueue::default();
    let generation = queue.generation();
    assert!(queue.try_start_remote_fetch());
    assert!(queue.is_busy());
    // No second fetch or slot-holding background job while one is in flight.
    assert!(!queue.try_start_remote_fetch());
    assert!(!queue.try_start_background());

    // `+` during a slow fetch is not stalled behind it.
    assert_eq!(
        queue.enqueue_user(INDEX, "stage"),
        QueueDispatch::RunUser("stage")
    );
    // Its status-only refresh queues behind the stage, not behind the fetch.
    assert_eq!(queue.request_refresh(status(&["/repo"])), None);
    assert_eq!(
        queue.finish_active(generation),
        QueueDispatch::RunRefresh(status(&["/repo"]))
    );
    assert_eq!(queue.finish_active(generation), QueueDispatch::Idle);

    // An idle status refresh also runs during the fetch.
    assert_eq!(
        queue.request_refresh(status(&["/repo"])),
        Some(status(&["/repo"]))
    );
    assert_eq!(queue.finish_active(generation), QueueDispatch::Idle);

    // The fetch ends -> one full refresh shows what it brought in.
    assert_eq!(
        queue.finish_remote_fetch(generation),
        QueueDispatch::RunRefresh(GitRefreshScope::Full)
    );
    assert_eq!(queue.finish_active(generation), QueueDispatch::Idle);
    assert!(!queue.is_busy());
}

#[test]
fn exclusive_jobs_wait_for_the_fetch_and_keep_fifo_order() {
    let mut queue: GitOpQueue<&str> = GitOpQueue::default();
    let generation = queue.generation();
    assert!(queue.try_start_remote_fetch());

    // Push waits for the fetch; a later stage must not overtake it (it would change the commit).
    assert_eq!(queue.enqueue_user(EXCL, "commit"), QueueDispatch::Idle);
    assert_eq!(queue.enqueue_user(INDEX, "stage"), QueueDispatch::Idle);
    assert!(!queue.is_user_busy());

    // Fetch ends -> commit, then stage, then the merged full refresh.
    assert_eq!(
        queue.finish_remote_fetch(generation),
        QueueDispatch::RunUser("commit")
    );
    assert_eq!(queue.request_refresh(status(&["/repo"])), None);
    assert_eq!(
        queue.finish_active(generation),
        QueueDispatch::RunUser("stage")
    );
    assert_eq!(
        queue.finish_active(generation),
        QueueDispatch::RunRefresh(GitRefreshScope::Full)
    );
}

#[test]
fn fetch_finishing_during_a_user_job_defers_its_refresh() {
    let mut queue: GitOpQueue<&str> = GitOpQueue::default();
    let generation = queue.generation();
    assert!(queue.try_start_remote_fetch());
    assert_eq!(
        queue.enqueue_user(INDEX, "stage"),
        QueueDispatch::RunUser("stage")
    );
    assert_eq!(queue.finish_remote_fetch(generation), QueueDispatch::Idle);
    assert!(queue.is_user_busy());
    assert_eq!(
        queue.finish_active(generation),
        QueueDispatch::RunRefresh(GitRefreshScope::Full)
    );
}

#[test]
fn status_refreshes_merge_roots_and_full_wins() {
    let mut queue: GitOpQueue<&str> = GitOpQueue::default();
    let generation = queue.generation();
    assert_eq!(queue.enqueue_user(INDEX, "a"), QueueDispatch::RunUser("a"));
    assert_eq!(queue.request_refresh(status(&["/a"])), None);
    assert_eq!(queue.request_refresh(status(&["/b"])), None);
    assert_eq!(
        queue.finish_active(generation),
        QueueDispatch::RunRefresh(status(&["/a", "/b"]))
    );

    assert_eq!(queue.enqueue_user(INDEX, "b"), QueueDispatch::Idle);
    assert_eq!(queue.request_refresh(status(&["/a"])), None);
    assert_eq!(queue.request_refresh(GitRefreshScope::Full), None);
    assert_eq!(queue.finish_active(generation), QueueDispatch::RunUser("b"));
    assert_eq!(
        queue.finish_active(generation),
        QueueDispatch::RunRefresh(GitRefreshScope::Full)
    );
}

#[test]
fn changed_files_merge_and_other_refreshes_cover_them() {
    let files = |paths: &[&str]| GitRefreshScope::Files(paths.iter().map(PathBuf::from).collect());
    assert_eq!(files(&["/a"]).merge(files(&["/b"])), files(&["/a", "/b"]));
    assert_eq!(files(&["/a"]).merge(status(&["/"])), GitRefreshScope::Full);
    assert_eq!(status(&["/"]).merge(files(&["/a"])), GitRefreshScope::Full);
    assert_eq!(
        GitRefreshScope::Full.merge(files(&["/a"])),
        GitRefreshScope::Full
    );
}

#[test]
fn snapshot_started_before_an_optimistic_stage_is_stale() {
    let mut queue: GitOpQueue<&str> = GitOpQueue::default();
    let generation = queue.generation();

    // A periodic refresh starts and records its epoch ...
    assert!(queue.try_start_background());
    let refresh_epoch = queue.snapshot_epoch();
    assert!(queue.is_snapshot_current(refresh_epoch));

    // ... the user clicks `+` (optimistic update) and the stage queues behind the refresh ...
    assert_eq!(queue.enqueue_user(INDEX, "stage"), QueueDispatch::Idle);
    // ... so the refresh result that arrives now must not roll the row back.
    assert!(!queue.is_snapshot_current(refresh_epoch));
    assert_eq!(
        queue.finish_active(generation),
        QueueDispatch::RunUser("stage")
    );
    // Still stale once the stage runs: the snapshot predates it.
    assert!(!queue.is_snapshot_current(refresh_epoch));

    // The refresh after the stage is current and applies.
    assert_eq!(queue.request_refresh(status(&["/repo"])), None);
    assert_eq!(
        queue.finish_active(generation),
        QueueDispatch::RunRefresh(status(&["/repo"]))
    );
    let after = queue.snapshot_epoch();
    assert!(queue.is_snapshot_current(after));

    // A second click while that refresh runs makes it stale too (no back-and-forth).
    assert_eq!(queue.enqueue_user(INDEX, "unstage"), QueueDispatch::Idle);
    assert!(!queue.is_snapshot_current(after));
}

#[test]
fn snapshot_is_stale_while_user_jobs_wait_for_a_fetch() {
    let mut queue: GitOpQueue<&str> = GitOpQueue::default();
    let generation = queue.generation();
    assert!(queue.try_start_remote_fetch());
    assert_eq!(queue.enqueue_user(EXCL, "commit"), QueueDispatch::Idle);
    let epoch = queue.snapshot_epoch();
    // Even with an unchanged epoch, a queued user job makes the snapshot stale.
    assert!(!queue.is_snapshot_current(epoch));
    assert_eq!(
        queue.finish_remote_fetch(generation),
        QueueDispatch::RunUser("commit")
    );
    assert!(queue.is_snapshot_current(epoch));
    queue.clear();
    assert!(!queue.is_snapshot_current(epoch));
}
