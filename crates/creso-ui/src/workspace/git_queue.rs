//! Sequential Git operation scheduler preventing concurrent `.git` lock contention.
//!
//! Mirrors VS Code / Cursor's `@sequentialize` repository execution model:
//! - Background auto-fetches / auto-refreshes are skipped whenever any operation is already active.
//! - User-initiated operations (`Sync`, `Pull`, `Push`, `Commit`, etc.) queue behind an in-flight
//!   background fetch instead of racing on `.git/index.lock` or `FETCH_HEAD`.
//! - Explicit refresh requests made during an operation coalesce into a single follow-up refresh.

use std::collections::VecDeque;

/// Priority class of an in-flight Git operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GitJobClass {
    /// Periodic background status refresh or auto-fetch.
    Background,
    /// User-triggered Git action (sync, pull, push, commit, stage, checkout, etc.).
    User,
}

/// Action returned when submitting or finishing a job in [`GitOpQueue`].
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum QueueDispatch<T> {
    /// Start running this user job immediately.
    RunUser(T),
    /// Start running a coalesced status refresh immediately.
    RunRefresh,
    /// Nothing to run right now (either queued for later or idle).
    Idle,
}

/// Pure, GPUI-independent queue state machine serializing Git operations per workspace.
pub(crate) struct GitOpQueue<T> {
    generation: u64,
    active: Option<GitJobClass>,
    pending_user: VecDeque<T>,
    pending_refresh: bool,
}

impl<T> Default for GitOpQueue<T> {
    fn default() -> Self {
        Self {
            generation: 0,
            active: None,
            pending_user: VecDeque::new(),
            pending_refresh: false,
        }
    }
}

impl<T> GitOpQueue<T> {
    /// Returns the current queue generation (bumped on every [`Self::clear`]).
    #[must_use]
    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns `true` when any Git operation (background or user) is currently running.
    #[must_use]
    pub(crate) const fn is_busy(&self) -> bool {
        self.active.is_some()
    }

    /// Returns `true` when a user-initiated Git operation is running.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn is_user_busy(&self) -> bool {
        matches!(self.active, Some(GitJobClass::User))
    }

    /// Attempts to start a background auto-refresh/auto-fetch.
    ///
    /// Returns `true` if the caller may start the background job immediately; `false` if any
    /// operation is already running or queued (so background work never races with user work).
    pub(crate) fn try_start_background(&mut self) -> bool {
        if self.active.is_some() || !self.pending_user.is_empty() {
            return false;
        }
        self.active = Some(GitJobClass::Background);
        true
    }

    /// Requests a non-background status refresh (e.g. after saving a file or clicking Refresh).
    ///
    /// If idle, reserves the slot and returns `true`; otherwise coalesces the request to run once
    /// the active operation completes.
    pub(crate) fn request_refresh(&mut self) -> bool {
        if self.active.is_none() && self.pending_user.is_empty() {
            self.active = Some(GitJobClass::Background);
            true
        } else {
            self.pending_refresh = true;
            false
        }
    }

    /// Submits a user-initiated Git operation.
    ///
    /// Runs immediately when idle; queues behind any currently running operation (such as an
    /// in-flight background auto-fetch) so the click is never lost and `.git` never races.
    pub(crate) fn enqueue_user(&mut self, job: T) -> QueueDispatch<T> {
        if self.active.is_none() {
            self.active = Some(GitJobClass::User);
            QueueDispatch::RunUser(job)
        } else {
            self.pending_user.push_back(job);
            QueueDispatch::Idle
        }
    }

    /// Marks the currently active operation as finished and returns the next item to dispatch.
    ///
    /// Completions from an earlier `generation` (before [`Self::clear`]) are ignored so a job from
    /// a previous project never frees the current project's queue slot.
    pub(crate) fn finish_active(&mut self, generation: u64) -> QueueDispatch<T> {
        if generation != self.generation {
            return QueueDispatch::Idle;
        }
        if let Some(next_user) = self.pending_user.pop_front() {
            self.active = Some(GitJobClass::User);
            return QueueDispatch::RunUser(next_user);
        }
        if self.pending_refresh {
            self.pending_refresh = false;
            self.active = Some(GitJobClass::Background);
            return QueueDispatch::RunRefresh;
        }
        self.active = None;
        QueueDispatch::Idle
    }

    /// Clears queued jobs (e.g. when switching projects) and invalidates in-flight completions.
    pub(crate) fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.active = None;
        self.pending_user.clear();
        self.pending_refresh = false;
    }
}

#[cfg(test)]
mod tests {
    use super::{GitOpQueue, QueueDispatch};

    #[test]
    fn background_skips_while_busy_and_user_waits_for_background() {
        let mut queue: GitOpQueue<&str> = GitOpQueue::default();

        assert!(queue.try_start_background());
        assert!(queue.is_busy());
        assert!(!queue.is_user_busy());
        // Second background tick is skipped while first is running.
        assert!(!queue.try_start_background());

        // User clicks Sync while background auto-fetch is running -> queued cleanly.
        assert_eq!(queue.enqueue_user("sync"), QueueDispatch::Idle);
        // Refresh requested during run -> coalesced.
        assert!(!queue.request_refresh());

        // Background fetch finishes -> queued user Sync dispatches immediately (before refresh).
        let generation = queue.generation();
        assert_eq!(
            queue.finish_active(generation),
            QueueDispatch::RunUser("sync")
        );
        assert!(queue.is_user_busy());

        // User Sync finishes -> coalesced refresh runs once.
        assert_eq!(queue.finish_active(generation), QueueDispatch::RunRefresh);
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
            queue.enqueue_user("commit"),
            QueueDispatch::RunUser("commit")
        );
        assert_eq!(queue.enqueue_user("push"), QueueDispatch::Idle);
        assert_eq!(queue.enqueue_user("fetch"), QueueDispatch::Idle);

        assert_eq!(
            queue.finish_active(generation),
            QueueDispatch::RunUser("push")
        );
        assert_eq!(
            queue.finish_active(generation),
            QueueDispatch::RunUser("fetch")
        );
        assert_eq!(queue.finish_active(generation), QueueDispatch::Idle);
    }

    #[test]
    fn clear_resets_active_and_pending_state() {
        let mut queue: GitOpQueue<&str> = GitOpQueue::default();
        assert_eq!(queue.enqueue_user("sync"), QueueDispatch::RunUser("sync"));
        assert_eq!(queue.enqueue_user("pull"), QueueDispatch::Idle);
        assert!(!queue.request_refresh());

        queue.clear();
        assert!(!queue.is_busy());
        assert!(queue.try_start_background());
    }

    #[test]
    fn stale_completion_after_clear_does_not_free_new_job() {
        let mut queue: GitOpQueue<&str> = GitOpQueue::default();
        let gen_a = queue.generation();
        assert_eq!(queue.enqueue_user("a"), QueueDispatch::RunUser("a"));

        queue.clear();
        let gen_b = queue.generation();
        assert_ne!(gen_a, gen_b);
        assert_eq!(queue.enqueue_user("b"), QueueDispatch::RunUser("b"));

        // Stale completion from job A must not free B's slot or allow background work.
        assert_eq!(queue.finish_active(gen_a), QueueDispatch::Idle);
        assert!(queue.is_user_busy());
        assert!(!queue.try_start_background());

        // B's own completion frees the queue.
        assert_eq!(queue.finish_active(gen_b), QueueDispatch::Idle);
        assert!(!queue.is_busy());
        assert!(queue.try_start_background());
    }
}
