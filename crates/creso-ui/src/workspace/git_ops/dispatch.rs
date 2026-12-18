//! Dispatching the serialized Git operation queue: user jobs, coalesced refreshes, and the end
//! of a background network fetch.

use gpui_kit::{Context, Window};

use super::GitQueuedJob;
use crate::git_panel::GitOperationStatus;
use crate::workspace::CresoWorkspace;
use crate::workspace::git_queue::{GitUserJobKind, QueueDispatch};

impl CresoWorkspace {
    /// Enqueues a user-initiated Git action so it never races with background auto-fetch or
    /// another Git command.
    pub(in crate::workspace) fn enqueue_git_user_job(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
        job: impl FnOnce(&mut Self, &mut Window, &mut Context<'_, Self>) + 'static,
    ) {
        self.enqueue_git_job(GitUserJobKind::Exclusive, window, cx, job);
    }

    pub(super) fn enqueue_git_job(
        &mut self,
        kind: GitUserJobKind,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
        job: impl FnOnce(&mut Self, &mut Window, &mut Context<'_, Self>) + 'static,
    ) {
        match self.git.queue.enqueue_user(kind, Box::new(job)) {
            QueueDispatch::Idle => {
                if !self
                    .git
                    .operation_status
                    .as_ref()
                    .is_some_and(GitOperationStatus::is_busy)
                {
                    self.git.operation_status =
                        Some(GitOperationStatus::Queued("Waiting for Git…"));
                    cx.notify();
                }
            }
            dispatch => self.run_git_dispatch(dispatch, window, cx),
        }
    }

    fn run_git_dispatch(
        &mut self,
        dispatch: QueueDispatch<GitQueuedJob>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match dispatch {
            QueueDispatch::RunUser(job) => {
                self.clear_queued_git_statuses();
                job(self, window, cx);
            }
            QueueDispatch::RunRefresh(scope) => {
                self.clear_queued_git_statuses();
                self.spawn_git_refresh(scope, window, cx);
            }
            QueueDispatch::Idle => {}
        }
    }

    /// Marks the currently active Git queue step complete and dispatches the next queued job
    /// (or coalesced status refresh). Ignores completions from before a project switch.
    pub(in crate::workspace) fn finish_git_queue_step(
        &mut self,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if generation != self.git.queue.generation() {
            return;
        }
        self.git.remote_cancel = None;
        let dispatch = self.git.queue.finish_active(generation);
        self.run_git_dispatch(dispatch, window, cx);
    }

    /// Ends a background network fetch and dispatches what waited for it.
    pub(super) fn finish_git_remote_fetch(
        &mut self,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let dispatch = self.git.queue.finish_remote_fetch(generation);
        self.run_git_dispatch(dispatch, window, cx);
    }
}
