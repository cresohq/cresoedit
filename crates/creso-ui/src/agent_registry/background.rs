//! Actions on the background work of a live agent chat.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use creso_agents::LocalSessionId;
use gpui_kit::{App, BorrowAppContext};
use tracing::warn;

use super::AgentRegistry;
use super::events::AUTO_PARK_AFTER_TURN_DELAY;
use super::runtime::normalize_workspace_path;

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
    pub(crate) fn stop_background_task(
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
}
