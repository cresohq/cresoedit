//! Parking idle agent CLI subprocesses: the chat stays, its process is closed until the next
//! prompt reconnects it.

use std::path::PathBuf;

use creso_agents::LocalSessionId;
use gpui_kit::{App, BorrowAppContext};
use tracing::info;

use super::AgentRegistry;
use crate::agent_panel::AgentSessionState;

impl AgentRegistry {
    /// Parks every idle connected CLI subprocess across all workspaces except `except`.
    pub(crate) fn park_idle_subprocesses(except: Option<LocalSessionId>, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let parked: Vec<(PathBuf, String)> = cx.update_global::<Self, _>(|reg, _| {
            let mut to_park: Vec<(PathBuf, LocalSessionId)> = Vec::new();
            for (path, rt) in &reg.workspaces {
                for local_id in rt.parkable_session_ids(except) {
                    to_park.push((path.clone(), local_id));
                }
            }
            let mut parked = Vec::new();
            for (path, local_id) in to_park {
                reg.close_hub_session(local_id);
                if let Some(rt) = reg.workspaces.get_mut(&path)
                    && let Some(s) = rt.session_mut(local_id)
                {
                    parked.push((path, s.chat_id.clone()));
                    s.mark_parked();
                }
                info!(local_id, "Parked idle agent subprocess");
            }
            parked
        });
        for (path, chat_id) in parked {
            crate::creso_mcp::revoke_chat(&path, &chat_id, cx);
        }
    }

    /// Parks a single session if it is still idle and safely resumable.
    pub(crate) fn park_session_if_auto_parkable(local_id: LocalSessionId, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let parked = cx.update_global::<Self, _>(|reg, _| {
            let path = reg.session_index.get(&local_id)?.clone();
            let rt = reg.workspaces.get_mut(&path)?;
            let can_park = rt
                .session(local_id)
                .is_some_and(AgentSessionState::can_auto_park_after_turn);
            if !can_park {
                return None;
            }
            reg.hub.close_session(local_id);
            let chat_id = rt.session_mut(local_id).map(|s| {
                s.mark_parked();
                s.chat_id.clone()
            });
            info!(local_id, "Auto-parked finished agent subprocess");
            Some((path, chat_id))
        });
        if let Some((cwd, chat_id)) = parked {
            if let Some(chat_id) = chat_id {
                crate::creso_mcp::revoke_chat(&cwd, &chat_id, cx);
            }
            Self::notify_workspace_windows(&cwd, cx);
        }
    }
}
