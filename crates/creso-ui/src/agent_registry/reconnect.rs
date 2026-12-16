//! Attaching a dormant chat to a new CLI subprocess (see `ensure_session_connected`).

use std::path::Path;
use std::time::Instant;

use creso_agents::{AccountProfile, AgentRunState, LocalSessionId, ProviderId, SessionLaunchSpec};
use gpui_kit::{App, BorrowAppContext};

use super::AgentRegistry;

/// Shown instead of connecting a chat whose account profile no longer exists.
pub(super) fn missing_profile_notice() -> String {
    String::from(
        "The account profile this chat used is gone. Pick an account in the account menu at \
         the top of the chat to continue; the conversation so far will be sent with your next \
         message.",
    )
}

impl AgentRegistry {
    pub(super) fn record_connect_error(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        message: String,
        cx: &mut App,
    ) {
        cx.update_global::<Self, _>(|reg, _| {
            if let Some(rt) = reg.workspaces.get_mut(canonical_cwd)
                && let Some(s) = rt.session_mut(local_id)
            {
                s.last_error = Some(message);
                s.run_state = AgentRunState::Error;
            }
        });
        Self::notify_workspace_windows(canonical_cwd, cx);
    }

    pub(super) fn spawn_reconnected_session(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        provider: ProviderId,
        profile: Option<&AccountProfile>,
        (spec, mcp): (SessionLaunchSpec, crate::extension_mcp::SessionMcp),
        cx: &mut App,
    ) -> LocalSessionId {
        let new_id = cx.update_global::<Self, _>(|reg, cx| match reg.hub.spawn_session(spec) {
            Ok(live_id) => {
                if let Some(rt) = reg.workspaces.get_mut(canonical_cwd)
                    && let Some(s) = rt.session_mut(local_id)
                {
                    s.local_id = live_id;
                    s.apply_profile(profile);
                    s.set_mcp(mcp);
                    s.hub_connected = true;
                    s.run_state = AgentRunState::Connecting;
                    s.turn_started_at = Some(Instant::now());
                    s.last_error = None;
                }
                reg.session_index.remove(&local_id);
                reg.session_index
                    .insert(live_id, canonical_cwd.to_path_buf());
                live_id
            }
            Err(err) => {
                let mut failed_chat_id = None;
                if let Some(rt) = reg.workspaces.get_mut(canonical_cwd)
                    && let Some(s) = rt.session_mut(local_id)
                {
                    failed_chat_id = Some(s.chat_id.clone());
                    s.last_error = Some(format!(
                        "Failed to reconnect {}: {err}",
                        provider.display_name()
                    ));
                    s.run_state = AgentRunState::Error;
                }
                if let Some(chat_id) = failed_chat_id {
                    crate::creso_mcp::revoke_chat(canonical_cwd, &chat_id, cx);
                }
                local_id
            }
        });

        Self::ensure_working_timer_running(cx);
        Self::notify_workspace_windows(canonical_cwd, cx);
        new_id
    }
}
