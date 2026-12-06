//! Actions on the background work of a live agent chat.

use std::path::Path;

use creso_agents::LocalSessionId;
use gpui_kit::{App, BorrowAppContext};
use tracing::warn;

use super::AgentRegistry;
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

    /// Background work changed. Once the last pending item is done, the normal park rules
    /// apply again.
    pub(super) fn handle_background_changed(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) {
        let parkable = cx.update_global::<Self, _>(|reg, cx| {
            reg.persist_live_session_throttled(canonical_cwd, local_id, cx);
            reg.workspaces
                .get(canonical_cwd)
                .and_then(|rt| rt.session(local_id))
                .is_some_and(|s| !s.messages.is_empty() && s.can_auto_park_after_turn())
        });
        if parkable {
            Self::schedule_auto_park(local_id, canonical_cwd.to_path_buf(), cx);
        }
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
