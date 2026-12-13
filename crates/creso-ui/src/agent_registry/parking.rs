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
        cx.update_global::<Self, _>(|reg, _| {
            let mut to_park: Vec<(PathBuf, LocalSessionId)> = Vec::new();
            for (path, rt) in &reg.workspaces {
                for local_id in rt.parkable_session_ids(except) {
                    to_park.push((path.clone(), local_id));
                }
            }
            for (path, local_id) in to_park {
                reg.close_hub_session(local_id);
                if let Some(rt) = reg.workspaces.get_mut(&path)
                    && let Some(s) = rt.session_mut(local_id)
                {
                    s.mark_parked();
                }
                info!(local_id, "Parked idle agent subprocess");
            }
        });
    }

    /// Parks a single session if it is still idle and safely resumable.
    pub(crate) fn park_session_if_auto_parkable(local_id: LocalSessionId, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let parked_cwd = cx.update_global::<Self, _>(|reg, _| {
            let path = reg.session_index.get(&local_id)?.clone();
            let rt = reg.workspaces.get_mut(&path)?;
            let can_park = rt
                .session(local_id)
                .is_some_and(AgentSessionState::can_auto_park_after_turn);
            if !can_park {
                return None;
            }
            reg.hub.close_session(local_id);
            if let Some(s) = rt.session_mut(local_id) {
                s.mark_parked();
            }
            info!(local_id, "Auto-parked finished agent subprocess");
            Some(path)
        });
        if let Some(cwd) = parked_cwd {
            Self::notify_workspace_windows(&cwd, cx);
        }
    }
}
