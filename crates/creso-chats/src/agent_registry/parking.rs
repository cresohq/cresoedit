//! Parking idle agent CLI subprocesses: the chat stays, its process is closed until the next
//! prompt reconnects it.

use std::path::{Path, PathBuf};

use crate::context::Cx;
use crate::tools::Tools;
use creso_agents::{LocalSessionId, ProviderId};
use tracing::info;

use super::AgentRegistry;

impl AgentRegistry {
    /// Parks every idle connected CLI subprocess across all workspaces except `except` and those
    /// whose suggestion may still arrive: they are parked a moment after their turn anyway.
    pub fn park_idle_subprocesses(except: Option<LocalSessionId>, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let (now, instant) = (cx.time(), cx.now());
        let parked: Vec<(PathBuf, String)> = cx.update_global::<Self, _>(|reg, _| {
            let mut to_park: Vec<(PathBuf, LocalSessionId)> = Vec::new();
            for (path, rt) in &reg.workspaces {
                for local_id in rt.parkable_session_ids(except, now) {
                    let waits = rt
                        .session(local_id)
                        .is_some_and(|s| s.is_awaiting_prompt_suggestion(instant));
                    if !waits {
                        to_park.push((path.clone(), local_id));
                    }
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
            Tools::revoke_chat(&path, &chat_id, cx);
        }
    }

    /// Whether a chat of `provider` starts with next-message suggestions.
    pub(super) fn asks_for_suggestions(provider: ProviderId, cx: &Cx<'_>) -> bool {
        provider.supports_prompt_suggestions()
            && cx
                .settings()
                .is_some_and(|settings| settings.prompt_suggestions)
    }

    /// Applies a change of the next-message suggestions setting: turning it off clears every open
    /// suggestion, and idle connected sessions of suggestion-capable providers are parked so their
    /// next turn reconnects with the updated capability.
    pub fn follow_prompt_suggestions_setting(enabled: bool, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let now = cx.time();
        let parked: Vec<(PathBuf, String)> = cx.update_global::<Self, _>(|reg, _| {
            let mut to_park: Vec<(PathBuf, LocalSessionId)> = Vec::new();
            for (path, rt) in &mut reg.workspaces {
                for session in &mut rt.sessions {
                    if !enabled {
                        session.clear_prompt_suggestion();
                    }
                    if session.provider.supports_prompt_suggestions()
                        && session.can_auto_park_after_turn(now)
                    {
                        to_park.push((path.clone(), session.local_id));
                    }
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
            }
            parked
        });
        for (path, chat_id) in parked {
            Tools::revoke_chat(&path, &chat_id, cx);
        }
    }

    /// Parks a single session if it is still idle and safely resumable, and no suggestion of its
    /// last turn may still arrive.
    pub fn park_session_if_auto_parkable(local_id: LocalSessionId, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let (now, instant) = (cx.time(), cx.now());
        let parked = cx.update_global::<Self, _>(|reg, _| {
            let path = reg.session_index.get(&local_id)?.clone();
            let rt = reg.workspaces.get_mut(&path)?;
            let can_park = rt.session(local_id).is_some_and(|s| {
                s.can_auto_park_after_turn(now) && !s.is_awaiting_prompt_suggestion(instant)
            });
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
        if let Some((cwd, Some(chat_id))) = parked {
            Tools::revoke_chat(&cwd, &chat_id, cx);
        }
    }

    /// Before a queued prompt goes to the running agent of `local_id`: starts the agent again
    /// when the picked model or prompt-suggestions setting needs it. The queue continues once the
    /// agent is connected.
    pub(super) fn restart_before_queue(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut Cx<'_>,
    ) -> bool {
        let now = cx.time();
        let suggestions_enabled = cx.settings().is_some_and(|s| s.prompt_suggestions);
        let due = Self::with_session_mut(canonical_cwd, local_id, cx, |s| {
            s.model_restart.holds_queue = s.is_model_restart_due(now)
                || s.is_prompt_suggestions_restart_due(suggestions_enabled, now);
            s.model_restart.holds_queue
        }) == Some(true);
        if due {
            // The restart gives the session a new ID, and the caller may still handle the end of
            // the turn under the old one.
            let cwd = canonical_cwd.to_path_buf();
            cx.defer(move |cx| {
                Self::ensure_session_connected(&cwd, local_id, cx);
                // Only a chat that could not start again still has the old ID.
                Self::with_session_mut(&cwd, local_id, cx, |s| {
                    s.model_restart.holds_queue = false;
                });
                Self::fire_turn_watcher(&cwd, local_id, None, false, cx);
            });
        }
        due
    }
}
