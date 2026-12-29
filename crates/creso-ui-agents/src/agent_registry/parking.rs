//! Parking idle agent CLI subprocesses: the chat stays, its process is closed until the next
//! prompt reconnects it.

use std::path::{Path, PathBuf};

use crate::context::Cx;
use creso_agents::LocalSessionId;
use tracing::info;

use super::AgentRegistry;

impl AgentRegistry {
    /// Parks every idle connected CLI subprocess across all workspaces except `except`.
    pub fn park_idle_subprocesses(except: Option<LocalSessionId>, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let now = cx.time();
        let parked: Vec<(PathBuf, String)> = cx.update_global::<Self, _>(|reg, _| {
            let mut to_park: Vec<(PathBuf, LocalSessionId)> = Vec::new();
            for (path, rt) in &reg.workspaces {
                for local_id in rt.parkable_session_ids(except, now) {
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
            cx.revoke_chat(&path, &chat_id);
        }
    }

    /// Parks a single session if it is still idle and safely resumable.
    pub fn park_session_if_auto_parkable(local_id: LocalSessionId, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let now = cx.time();
        let parked = cx.update_global::<Self, _>(|reg, _| {
            let path = reg.session_index.get(&local_id)?.clone();
            let rt = reg.workspaces.get_mut(&path)?;
            let can_park = rt
                .session(local_id)
                .is_some_and(|s| s.can_auto_park_after_turn(now));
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
                cx.revoke_chat(&cwd, &chat_id);
            }
            Self::notify_workspace_windows(&cwd, cx);
        }
    }

    /// Before a queued prompt goes to the running agent of `local_id`: starts the agent again
    /// when the picked model needs it. The queue continues once the agent is connected.
    pub(super) fn restart_before_queue(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut Cx<'_>,
    ) -> bool {
        let now = cx.time();
        let due = Self::with_session_mut(canonical_cwd, local_id, false, cx, |s| {
            s.model_restart.holds_queue = s.is_model_restart_due(now);
            s.model_restart.holds_queue
        }) == Some(true);
        if due {
            // The restart gives the session a new ID, and the caller may still handle the end of
            // the turn under the old one.
            let cwd = canonical_cwd.to_path_buf();
            cx.defer(move |cx| {
                Self::ensure_session_connected(&cwd, local_id, cx);
                // Only a chat that could not start again still has the old ID.
                Self::with_session_mut(&cwd, local_id, false, cx, |s| {
                    s.model_restart.holds_queue = false;
                });
                Self::fire_turn_watcher(&cwd, local_id, None, false, cx);
            });
        }
        due
    }
}
