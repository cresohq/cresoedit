//! Sequential Git operation scheduler preventing concurrent `.git` lock contention.
//!
//! Mirrors VS Code / Cursor's `@sequentialize` repository execution model:
//! - Background auto-refreshes are skipped whenever any operation is already active.
//! - User-initiated operations (`Sync`, `Pull`, `Push`, `Commit`, etc.) queue behind each other
//!   instead of racing on `.git/index.lock` or `FETCH_HEAD`.
//! - Explicit refresh requests made during an operation coalesce into a single follow-up refresh.
//!
//! Automatic network fetches run outside the single operation slot: `git fetch` does not touch the
//! index, so index-only user actions (stage, unstage) run right away instead of waiting seconds
//! for a slow remote. Every other user action still waits for the fetch to finish.
//!
//! Every submitted user action bumps an epoch. A status snapshot taken before that (or while user
//! actions are still queued) is stale: applying it would undo the action's optimistic update.

use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;

/// Priority class of an in-flight Git operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GitJobClass {
    /// Periodic background status refresh.
    Background,
    /// User-triggered Git action (sync, pull, push, commit, stage, checkout, etc.).
    User,
}

/// What a user-initiated Git action touches, which decides what it may run alongside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GitUserJobKind {
    /// Only changes the index (stage, unstage): may run during a background network fetch.
    Index,
    /// Anything else (refs, remotes, working tree): waits for a background network fetch.
    Exclusive,
}

/// How much a coalesced refresh has to reload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GitRefreshScope {
    /// Status, branches, identity, history, stashes and submodules.
    Full,
    /// The same after only these files or folders changed, which Git answers much faster in a
    /// large project.
    Files(BTreeSet<PathBuf>),
    /// Only `git status` of these repository roots (after stage / unstage).
    Status(BTreeSet<PathBuf>),
}

impl GitRefreshScope {
    /// Status-only refresh of a single repository root.
    pub(crate) fn status_of(root: PathBuf) -> Self {
        Self::Status(BTreeSet::from([root]))
    }

    /// Combines two pending refreshes into one that covers both.
    #[must_use]
    fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Status(mut a), Self::Status(b)) => {
                a.extend(b);
                Self::Status(a)
            }
            (Self::Files(mut a), Self::Files(b)) => {
                a.extend(b);
                Self::Files(a)
            }
            _ => Self::Full,
        }
    }
}

/// Action returned when submitting or finishing a job in [`GitOpQueue`].
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum QueueDispatch<T> {
    /// Start running this user job immediately.
    RunUser(T),
    /// Start running a coalesced refresh immediately.
    RunRefresh(GitRefreshScope),
    /// Nothing to run right now (either queued for later or idle).
    Idle,
}

/// Pure, GPUI-independent queue state machine serializing Git operations per workspace.
pub(crate) struct GitOpQueue<T> {
    generation: u64,
    active: Option<GitJobClass>,
    pending_user: VecDeque<(GitUserJobKind, T)>,
    pending_refresh: Option<GitRefreshScope>,
    /// A background network fetch is running outside the operation slot.
    remote_fetch: bool,
    /// Bumped on every submitted user job; status snapshots from an older epoch are stale.
    user_epoch: u64,
}

impl<T> Default for GitOpQueue<T> {
    fn default() -> Self {
        Self {
            generation: 0,
            active: None,
            pending_user: VecDeque::new(),
            pending_refresh: None,
            remote_fetch: false,
            user_epoch: 0,
        }
    }
}

impl<T> GitOpQueue<T> {
    /// Returns the current queue generation (bumped on every [`Self::clear`]).
    #[must_use]
    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns `true` when any Git operation (background, user, or network fetch) is running.
    #[must_use]
    pub(crate) const fn is_busy(&self) -> bool {
        self.active.is_some() || self.remote_fetch
    }

    /// Returns `true` when a user-initiated Git operation is running.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn is_user_busy(&self) -> bool {
        matches!(self.active, Some(GitJobClass::User))
    }

    /// Returns `true` while a background network fetch is running.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn is_fetching(&self) -> bool {
        self.remote_fetch
    }

    /// Returns the epoch to record when a status snapshot starts.
    #[must_use]
    pub(crate) const fn snapshot_epoch(&self) -> u64 {
        self.user_epoch
    }

    /// Returns `true` when a status snapshot started at `epoch` may still be applied: no user job
    /// was submitted since and none is waiting to run.
    #[must_use]
    pub(crate) fn is_snapshot_current(&self, epoch: u64) -> bool {
        epoch == self.user_epoch && self.pending_user.is_empty()
    }

    /// Attempts to start a background job that holds the operation slot (status refresh, or a
    /// remote refresh for the branch picker).
    ///
    /// Returns `true` if the caller may start it immediately; `false` if any operation, queued
    /// user job, or network fetch is already in progress.
    pub(crate) fn try_start_background(&mut self) -> bool {
        if self.active.is_some() || !self.pending_user.is_empty() || self.remote_fetch {
            return false;
        }
        self.active = Some(GitJobClass::Background);
        true
    }

    /// Attempts to start an automatic network fetch outside the operation slot.
    ///
    /// Returns `false` when anything else is running or queued, or another fetch is in flight.
    /// Finish it with [`Self::finish_remote_fetch`].
    pub(crate) fn try_start_remote_fetch(&mut self) -> bool {
        if self.active.is_some() || !self.pending_user.is_empty() || self.remote_fetch {
            return false;
        }
        self.remote_fetch = true;
        true
    }

    /// Ends the background network fetch, requests a full refresh to show what it brought in,
    /// and returns what to run next. Ignores completions from before a [`Self::clear`].
    pub(crate) fn finish_remote_fetch(&mut self, generation: u64) -> QueueDispatch<T> {
        if generation != self.generation || !self.remote_fetch {
            return QueueDispatch::Idle;
        }
        self.remote_fetch = false;
        self.add_pending_refresh(GitRefreshScope::Full);
        if self.active.is_some() {
            return QueueDispatch::Idle;
        }
        self.dispatch_next()
    }

    /// Requests a refresh (e.g. after saving a file, clicking Refresh, or a mutation).
    ///
    /// If idle, reserves the slot and returns the scope to run now; otherwise coalesces the
    /// request to run once the active operation and queued user jobs complete.
    pub(crate) fn request_refresh(&mut self, scope: GitRefreshScope) -> Option<GitRefreshScope> {
        if self.active.is_none() && self.pending_user.is_empty() {
            self.active = Some(GitJobClass::Background);
            Some(scope)
        } else {
            self.add_pending_refresh(scope);
            None
        }
    }

    /// Submits a user-initiated Git operation.
    ///
    /// Runs immediately when nothing it conflicts with is running; otherwise queues it (FIFO) so
    /// the click is never lost and `.git` never races.
    pub(crate) fn enqueue_user(&mut self, kind: GitUserJobKind, job: T) -> QueueDispatch<T> {
        self.user_epoch = self.user_epoch.wrapping_add(1);
        if self.active.is_none() && self.pending_user.is_empty() && self.may_run(kind) {
            self.active = Some(GitJobClass::User);
            QueueDispatch::RunUser(job)
        } else {
            self.pending_user.push_back((kind, job));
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
        self.active = None;
        self.dispatch_next()
    }

    /// Clears queued jobs (e.g. when switching projects) and invalidates in-flight completions.
    pub(crate) fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.user_epoch = self.user_epoch.wrapping_add(1);
        self.active = None;
        self.pending_user.clear();
        self.pending_refresh = None;
        self.remote_fetch = false;
    }

    const fn may_run(&self, kind: GitUserJobKind) -> bool {
        matches!(kind, GitUserJobKind::Index) || !self.remote_fetch
    }

    fn add_pending_refresh(&mut self, scope: GitRefreshScope) {
        self.pending_refresh = Some(match self.pending_refresh.take() {
            Some(pending) => pending.merge(scope),
            None => scope,
        });
    }

    /// Picks the next job while the slot is free: the oldest user job (unless it must wait for a
    /// network fetch), then the coalesced refresh once no user job is waiting.
    fn dispatch_next(&mut self) -> QueueDispatch<T> {
        if let Some((kind, _)) = self.pending_user.front() {
            if self.may_run(*kind)
                && let Some((_, job)) = self.pending_user.pop_front()
            {
                self.active = Some(GitJobClass::User);
                return QueueDispatch::RunUser(job);
            }
            return QueueDispatch::Idle;
        }
        if let Some(scope) = self.pending_refresh.take() {
            self.active = Some(GitJobClass::Background);
            return QueueDispatch::RunRefresh(scope);
        }
        QueueDispatch::Idle
    }
}

#[cfg(test)]
mod tests;
