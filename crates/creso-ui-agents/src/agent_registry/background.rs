//! Actions on the background work of a live agent chat.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use async_channel::Receiver;
use creso_agents::{AgentEvent, BackgroundTaskState, LocalSessionId};
use gpui_kit::{App, BorrowAppContext};
use tracing::warn;

use super::AgentRegistry;
use super::background_follow::FollowEnd;
use super::events::AUTO_PARK_AFTER_TURN_DELAY;
use super::runtime::normalize_workspace_path;
use creso_ui_shared::background_task::FollowKey;

impl AgentRegistry {
    /// The agent started a turn on its own: save the notice and run the working timer.
    pub(super) fn handle_autonomous_turn_started(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) {
        cx.update_global::<Self, _>(|reg, cx| {
            reg.persist_live_session_inner(canonical_cwd, local_id, cx);
        });
        Self::ensure_working_timer_running(cx);
    }

    /// Background work changed. Once the last pending item is done, a waiting turn watcher
    /// (Creso Pilot, agent reviews) gets the turn's end and the normal park rules apply again.
    pub(super) fn handle_background_changed(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) {
        let settled = cx.update_global::<Self, _>(|reg, cx| {
            reg.persist_live_session_throttled(canonical_cwd, local_id, cx);
            reg.workspaces
                .get(canonical_cwd)
                .and_then(|rt| rt.session(local_id))
                .is_some_and(|s| {
                    !s.messages.is_empty()
                        && !s.run_state.is_busy()
                        && !s.background.keeps_alive(SystemTime::now())
                })
        });
        if settled {
            // Wait briefly: a finished task usually makes the agent start a follow-up turn,
            // whose own end then fires the watcher.
            Self::schedule_settled_check(canonical_cwd.to_path_buf(), local_id, cx);
        }
    }

    /// After the auto-park delay: report the turn's end to a waiting watcher, then park.
    fn schedule_settled_check(canonical_cwd: PathBuf, local_id: LocalSessionId, cx: &App) {
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(AUTO_PARK_AFTER_TURN_DELAY)
                .await;
            cx.update(|cx| {
                Self::fire_turn_watcher(&canonical_cwd, local_id, None, false, cx);
                Self::park_session_if_auto_parkable(local_id, cx);
                Self::evict_if_unused(&canonical_cwd, cx);
            });
        })
        .detach();
    }

    /// Fires the turn watcher at `deadline` if the chat has settled by then.
    pub(super) fn recheck_turn_watcher_at(
        canonical_cwd: PathBuf,
        local_id: LocalSessionId,
        deadline: SystemTime,
        cx: &App,
    ) {
        let delay = deadline
            .duration_since(SystemTime::now())
            .unwrap_or_default();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(delay).await;
            cx.update(|cx| Self::fire_turn_watcher(&canonical_cwd, local_id, None, false, cx));
        })
        .detach();
    }

    /// Asks the agent of `local_id` to stop one background task. The task leaves the chat when
    /// the agent reports it stopped.
    pub fn stop_background_task(
        cwd: &Path,
        local_id: LocalSessionId,
        task_id: String,
        cx: &mut App,
    ) {
        let Some(registry) = cx.try_global::<Self>() else {
            return;
        };
        if let Err(err) = registry.hub.stop_background_task(local_id, task_id) {
            warn!(local_id, error = %err, "Could not stop agent background task");
        }
        Self::notify_workspace_windows(&normalize_workspace_path(cwd), cx);
    }

    /// Stop request from the Remote Companion: stops `task_id` of the chat `chat_id` when the
    /// agent still runs it and accepts a stop request for it, like the desktop Stop button.
    pub(super) fn stop_remote_background_task(
        cwd: &Path,
        chat_id: &str,
        task_id: String,
        cx: &mut App,
    ) {
        let stoppable = cx.try_global::<Self>().and_then(|registry| {
            let session = registry
                .workspaces
                .get(&normalize_workspace_path(cwd))?
                .session_by_chat_id(chat_id)?;
            session
                .background
                .tasks()
                .iter()
                .any(|task| task.id == task_id && task.can_stop)
                .then_some(session.local_id)
        });
        if let Some(local_id) = stoppable {
            Self::stop_background_task(cwd, local_id, task_id, cx);
        } else {
            warn!(
                chat_id,
                "Remote stop for a background task that is gone or cannot stop"
            );
        }
    }

    /// Registers a terminal tab that follows background task `task_id` of `local_id`.
    ///
    /// The receiver gets the task's final state, or closes when the agent CLI is gone. `None`
    /// when the task is no longer running.
    pub fn follow_background_task(
        local_id: LocalSessionId,
        task_id: &str,
        cx: &mut App,
    ) -> Option<Receiver<BackgroundTaskState>> {
        let running = cx.try_global::<Self>().is_some_and(|registry| {
            registry
                .workspaces
                .values()
                .filter_map(|runtime| runtime.session(local_id))
                .any(|session| {
                    session
                        .background
                        .tasks()
                        .iter()
                        .any(|task| task.id == task_id)
                })
        });
        running.then(|| {
            let key = FollowKey {
                local_id,
                task_id: task_id.to_owned(),
            };
            cx.update_global::<Self, _>(|registry, _| registry.background_follows.add(key))
        })
    }

    /// Ends the follow tabs of work that `event` ends (a task, or the whole agent CLI).
    pub(super) fn end_background_follows(event: &AgentEvent, cx: &mut App) {
        let Some(end) = FollowEnd::from_event(event) else {
            return;
        };
        if cx
            .try_global::<Self>()
            .is_some_and(|registry| registry.background_follows.waits_for(&end))
        {
            cx.update_global::<Self, _>(|registry, _| registry.background_follows.end(&end));
        }
    }

    /// Closes the CLI of `local_id`. Its background commands end with it, and so do the
    /// terminal tabs that follow them (closing sends no `Exited` event).
    pub(super) fn close_hub_session(&mut self, local_id: LocalSessionId) {
        self.hub.close_session(local_id);
        self.background_follows.end_session(local_id);
    }
}
