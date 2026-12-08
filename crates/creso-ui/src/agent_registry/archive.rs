//! Background archive reads and CLI reconnects shared by desktop and Remote Companion.

use std::path::{Path, PathBuf};

use creso_agents::{
    AgentEvent, AgentRunState, ArchivedChat, ChatProfile, LocalSessionId, SessionLaunchSpec,
    StoredChat,
};
use gpui_kit::{App, BorrowAppContext};

use super::reconnect::missing_profile_notice;
use super::{AgentRegistry, SharedCliState, normalize_workspace_path};
use crate::agent_panel::AgentSessionState;
use crate::app_state::SharedAgentProfiles;

type RestoreCallback = Box<dyn FnOnce(Result<String, String>, &mut App)>;

/// How an archived chat comes back.
enum ArchiveReturn {
    /// Waiting for its CLI to connect.
    Connecting(AgentSessionState),
    /// Restored without a CLI because it needs the user first (its account profile is gone).
    Dormant(AgentSessionState),
}

pub(super) struct ArchiveConnection {
    entry: ArchivedChat,
    pub(super) session: AgentSessionState,
    done: RestoreCallback,
}

impl AgentRegistry {
    /// Loads a single archive entry, then reconnects it before moving it into the active store.
    pub(crate) fn restore_archived_chat(
        cwd: &Path,
        chat_id: &str,
        cx: &mut App,
        done: impl FnOnce(Result<String, String>, &mut App) + 'static,
    ) {
        let cwd = normalize_workspace_path(cwd);
        let Some(profiles) = cx
            .try_global::<SharedAgentProfiles>()
            .map(|p| p.config.clone())
        else {
            done(Err(String::from("Agent registry unavailable.")), cx);
            return;
        };
        let Some(entry) = cx
            .try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(&cwd))
            .and_then(|rt| {
                rt.visible_archived_chats(&profiles)
                    .find(|chat| chat.id == chat_id)
            })
            .cloned()
        else {
            done(Err(String::from("Archived chat not found.")), cx);
            return;
        };

        let started = cx.update_global::<Self, _>(|reg, _| {
            reg.workspaces
                .get_mut(&cwd)
                .is_some_and(|rt| rt.restoring_chats.insert(entry.id.clone()))
        });
        if !started {
            done(
                Err(String::from("This chat is already being restored.")),
                cx,
            );
            return;
        }
        Self::notify_workspace_windows(&cwd, cx);

        let (load_entry, load_cwd) = (entry.clone(), cwd.clone());
        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move { load_entry.load_for_workspace(&load_cwd) })
                .await
                .map_err(|err| format!("Failed to load archived chat: {err}"));
            cx.update(|cx| {
                let result =
                    result.and_then(|stored| Self::connect_archived_chat(&cwd, &entry, stored, cx));
                match result {
                    Ok(ArchiveReturn::Dormant(session)) => {
                        Self::restore_dormant_archive(&cwd, &entry, session, Box::new(done), cx);
                    }
                    Ok(ArchiveReturn::Connecting(session)) => {
                        cx.update_global::<Self, _>(|reg, _| {
                            reg.session_index.insert(session.local_id, cwd);
                            reg.archive_connections.insert(
                                session.local_id,
                                ArchiveConnection {
                                    entry,
                                    session,
                                    done: Box::new(done),
                                },
                            );
                        });
                    }
                    Err(err) => {
                        Self::finish_archive_restore(&cwd, &entry.id, Err(err), Box::new(done), cx);
                    }
                }
            });
        })
        .detach();
    }

    fn connect_archived_chat(
        cwd: &Path,
        entry: &ArchivedChat,
        stored: StoredChat,
        cx: &mut App,
    ) -> Result<ArchiveReturn, String> {
        let profiles = cx
            .try_global::<SharedAgentProfiles>()
            .map(|profiles| profiles.config.clone())
            .ok_or_else(|| String::from("Agent profiles unavailable."))?;
        if !cx
            .try_global::<Self>()
            .is_some_and(|reg| reg.is_current_archive(cwd, entry))
            || !profiles.is_provider_enabled(stored.provider)
        {
            return Err(String::from("Archived chat is no longer available."));
        }
        let provider = stored.provider;
        let binary = SharedCliState::resolve_binary(provider, &profiles, cx)
            .ok_or_else(|| format!("{} CLI is not installed yet.", provider.display_name()))?;
        let ChatProfile::Use(profile) =
            profiles.resolve_chat_profile(provider, stored.profile_id.as_deref())
        else {
            // Keep the chat's profile and session until the user picks another account.
            let local_id = cx.update_global::<Self, _>(|reg, _| {
                let id = reg.dormant_seq;
                reg.dormant_seq = id.saturating_add(1);
                id
            });
            let mut session = AgentSessionState::from_stored(local_id, stored, false);
            session.last_error = Some(missing_profile_notice());
            session.run_state = AgentRunState::Error;
            return Ok(ArchiveReturn::Dormant(session));
        };
        let profile = profile.cloned();
        let spec = SessionLaunchSpec {
            provider,
            binary,
            profile: profile.clone(),
            cwd: stored.cwd.clone(),
            resume_remote_id: stored
                .remote_session_id
                .clone()
                .filter(|id| !id.trim().is_empty() && id != "default" && id != "default-thread"),
            initial_model: stored.model_id.clone(),
            initial_config: profiles.preferred_config_for_workspace(&stored.cwd, provider),
            approval_mode: profiles.approval_mode_for_workspace(&stored.cwd),
            codex_network_access: profiles.codex_network_access,
            oneshot_text: false,
            unattended: false,
            extra_env: Vec::new(),
            restore_cwd: crate::pilot::chat_cwd_restore(cwd, &stored.cwd, &stored.title, cx),
        };
        let local_id = cx
            .update_global::<Self, _>(|reg, _| reg.hub.spawn_session(spec))
            .map_err(|err| format!("Failed to resume archived chat: {err}"))?;
        let mut session = AgentSessionState::from_stored(local_id, stored, true);
        session.apply_profile(profile.as_ref());
        Ok(ArchiveReturn::Connecting(session))
    }

    fn restore_dormant_archive(
        cwd: &PathBuf,
        entry: &ArchivedChat,
        mut session: AgentSessionState,
        done: RestoreCallback,
        cx: &mut App,
    ) {
        // A restored chat counts as opened when it joins the list, so the sidebar lists it first.
        session.opened_at_ms = super::open_order::now_epoch_ms();
        let result = cx.update_global::<Self, _>(|reg, _| {
            let Some(rt) = reg.workspaces.get_mut(cwd) else {
                return Err(String::from("Archived chat is no longer available."));
            };
            if !rt.chat_store.restore(entry, session.to_stored_chat(false)) {
                return Err(String::from("Archived chat is no longer available."));
            }
            reg.session_index.insert(session.local_id, cwd.clone());
            rt.sessions.push(session);
            Ok(entry.id.clone())
        });
        Self::finish_archive_restore(cwd, &entry.id, result, done, cx);
    }

    fn is_current_archive(&self, cwd: &Path, entry: &ArchivedChat) -> bool {
        self.workspaces
            .get(cwd)
            .and_then(|rt| rt.chat_store.archived_chat(&entry.id))
            .is_some_and(|current| current.same_version(entry))
    }

    /// A pending connection becomes an active session only once the CLI confirms it is ready.
    /// Returns whether the event should also be processed by the normal active-session path.
    pub(super) fn handle_archive_connection(
        cwd: &Path,
        local_id: LocalSessionId,
        event: &AgentEvent,
        cx: &mut App,
    ) -> bool {
        let failure = match event {
            AgentEvent::Connected { .. } => None,
            AgentEvent::Error { message, .. } => Some(message.clone()),
            AgentEvent::Exited { .. } => {
                Some(String::from("Agent exited before restoring the chat."))
            }
            _ => return false,
        };
        let finished = cx.update_global::<Self, _>(|reg, _| {
            let ArchiveConnection {
                entry,
                mut session,
                done,
            } = reg.archive_connections.remove(&local_id)?;
            session.opened_at_ms = super::open_order::now_epoch_ms();
            let result = if let Some(err) = failure {
                Err(err)
            } else if let Some(rt) = reg.workspaces.get_mut(cwd)
                && rt.chat_store.restore(&entry, session.to_stored_chat(false))
            {
                rt.sessions.push(session);
                Ok(entry.id.clone())
            } else {
                Err(String::from("Archived chat is no longer available."))
            };
            if result.is_err() {
                reg.close_hub_session(local_id);
                reg.session_index.remove(&local_id);
            }
            Some((entry.id, result, done))
        });
        let Some((chat_id, result, done)) = finished else {
            return false;
        };
        let connected = result.is_ok();
        let cwd = cwd.to_path_buf();
        cx.defer(move |cx| Self::finish_archive_restore(&cwd, &chat_id, result, done, cx));
        connected
    }

    fn finish_archive_restore(
        cwd: &PathBuf,
        chat_id: &str,
        result: Result<String, String>,
        done: RestoreCallback,
        cx: &mut App,
    ) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|reg, _| {
            if let Some(rt) = reg.workspaces.get_mut(cwd) {
                rt.restoring_chats.remove(chat_id);
            }
        });
        done(result, cx);
        Self::notify_workspace_windows(cwd, cx);
        Self::evict_if_unused(cwd, cx);
    }

    /// Permanently deletes an archived chat from its workspace.
    pub(crate) fn delete_archived_chat(cwd: &Path, chat_id: &str, cx: &mut App) -> bool {
        if !cx.has_global::<Self>() {
            return false;
        }
        let cwd = normalize_workspace_path(cwd);
        let deleted = cx.update_global::<Self, _>(|reg, cx| {
            let Some(rt) = reg.workspaces.get_mut(&cwd) else {
                return false;
            };
            if rt.restoring_chats.contains(chat_id)
                || rt.chat_store.archived_chat(chat_id).is_none()
            {
                return false;
            }
            rt.chat_store.delete_permanently(chat_id);
            let snapshot = rt.chat_store.take_persist_snapshot();
            reg.persistence.persist_async(cwd.clone(), snapshot, cx);
            true
        });
        if deleted {
            Self::notify_workspace_windows(&cwd, cx);
        }
        deleted
    }

    /// Permanently deletes the archived chats in `chat_ids`, skipping any being restored.
    /// Persists once and returns how many were removed.
    pub(crate) fn delete_archived_chats(cwd: &Path, chat_ids: &[String], cx: &mut App) -> usize {
        if !cx.has_global::<Self>() || chat_ids.is_empty() {
            return 0;
        }
        let cwd = normalize_workspace_path(cwd);
        let deleted = cx.update_global::<Self, _>(|reg, cx| {
            let Some(rt) = reg.workspaces.get_mut(&cwd) else {
                return 0;
            };
            let restoring = &rt.restoring_chats;
            let ids = chat_ids
                .iter()
                .map(String::as_str)
                .filter(|id| !restoring.contains(*id));
            let deleted = rt.chat_store.delete_archived(ids);
            if deleted > 0 {
                let snapshot = rt.chat_store.take_persist_snapshot();
                reg.persistence.persist_async(cwd.clone(), snapshot, cx);
            }
            deleted
        });
        if deleted > 0 {
            Self::notify_workspace_windows(&cwd, cx);
        }
        deleted
    }
}
