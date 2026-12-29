//! Background archive reads and CLI reconnects shared by desktop and Remote Companion.

use std::path::{Path, PathBuf};
use std::time::Instant;

use creso_agents::{
    AgentError, AgentEvent, AgentRunState, ApprovalMode, ArchivedChat, ChatProfile, LocalSessionId,
    SessionLaunchSpec, StoredChat,
};
use creso_core::clock::unix_millis;
use creso_kit::{App, BorrowAppContext};

use super::archive_restore::{
    CLI_NOT_INSTALLED, RESTORE_CANCELLED, RestorePrompt, RestoreStep, answer_permission,
    answer_plan, restore_prompt, step_restore,
};
use super::delegation::RunHost;
use super::reconnect::missing_profile_notice;
use super::{AgentRegistry, SharedCliState, normalize_workspace_path};
use crate::agent_panel::AgentSessionState;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

type RestoreCallback = Box<dyn FnOnce(Result<String, String>, &mut App)>;

/// How an archived chat comes back.
enum ArchiveReturn {
    /// Waiting for its CLI to connect.
    Connecting(AgentSessionState),
    /// Restored without a CLI because it needs the user first (its account profile is gone).
    Dormant(AgentSessionState),
}

pub(super) struct ArchiveConnection {
    cwd: PathBuf,
    entry: ArchivedChat,
    session: AgentSessionState,
    done: RestoreCallback,
}

impl AgentRegistry {
    /// Archives an active chat session, closes its subprocess, and persists the store.
    ///
    /// Returns the archived chat title if non-empty history was archived.
    pub fn archive_session(cwd: &Path, local_id: LocalSessionId, cx: &mut App) -> Option<String> {
        Self::archive_sessions(cwd, &[local_id], cx).pop()
    }

    /// Archives several chats: stores every one with messages, persists the store once, and
    /// closes their sessions. Rewinding chats are skipped; nothing happens until the store has
    /// loaded. Returns the titles of the chats that went into the archive.
    pub fn archive_sessions(cwd: &Path, local_ids: &[LocalSessionId], cx: &mut App) -> Vec<String> {
        if !cx.has_global::<Self>() || local_ids.is_empty() {
            return Vec::new();
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        for &local_id in local_ids {
            // Clear any waiting continue first so non-Pilot turn watchers fire on close.
            Self::clear_usage_limit_continue(&canonical_cwd, local_id, cx);
            let closed = Some(String::from(tr!("agents.archive.the_chat_was_closed")));
            Self::fire_turn_watcher(&canonical_cwd, local_id, closed, false, cx);
        }
        let archived_titles = cx.update_global::<Self, _>(|reg, cx| {
            let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) else {
                return Vec::new();
            };
            if rt.load_state != super::StoreLoadState::Loaded
                || rt.chat_store.load_error().is_some()
            {
                return Vec::new();
            }
            let archivable: Vec<LocalSessionId> = local_ids
                .iter()
                .copied()
                .filter(|&id| !rt.session(id).is_some_and(|s| s.rewinding))
                .collect();
            let mut titles = Vec::new();
            let mut archived_chat_ids = Vec::new();
            for &local_id in &archivable {
                let Some(stored) = rt.session(local_id).map(|s| s.to_stored_chat(true)) else {
                    continue;
                };
                archived_chat_ids.push(stored.id.clone());
                if stored.has_content()
                    || rt.chat_store.chats.iter().any(|chat| chat.id == stored.id)
                {
                    titles.push(stored.title.clone());
                    rt.chat_store.upsert(stored);
                }
            }
            for chat_id in archived_chat_ids {
                crate::host::revoke_chat(&canonical_cwd, &chat_id, cx);
            }
            if !titles.is_empty() {
                let snapshot = rt.chat_store.take_persist_snapshot();
                reg.persistence
                    .persist_async(canonical_cwd.clone(), snapshot, cx);
            }
            for &local_id in &archivable {
                reg.close_hub_session(local_id);
                reg.session_index.remove(&local_id);
            }
            if let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) {
                rt.sessions.retain(|s| !archivable.contains(&s.local_id));
            }
            titles
        });
        // Subagents of a closed chat have nobody left to answer.
        creso_agents::delegation::cancel_orphans(&mut RunHost(cx), &canonical_cwd);
        Self::reschedule_usage_limit_timer(cx);
        Self::evict_if_unused(&canonical_cwd, cx);
        Self::notify_archive_changed(&canonical_cwd, cx);
        archived_titles
    }

    /// Loads a single archive entry, then reconnects it before moving it into the active store.
    pub fn restore_archived_chat(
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
            done(
                Err(String::from(tr!(
                    "agents.shared.agent_registry_unavailable"
                ))),
                cx,
            );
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
            done(
                Err(String::from(tr!("agents.shared.archived_chat_not_found"))),
                cx,
            );
            return;
        };

        let started = cx.update_global::<Self, _>(|reg, _| {
            reg.workspaces
                .get_mut(&cwd)
                .is_some_and(|rt| rt.restoring_chats.insert(entry.id.clone()))
        });
        if !started {
            done(
                Err(String::from(tr!(
                    "agents.archive.this_chat_is_already_being_restored"
                ))),
                cx,
            );
            return;
        }
        Self::notify_workspace_windows(&cwd, cx);

        let (load_entry, load_cwd) = (entry.clone(), cwd.clone());
        let store_dir = cx.global::<Self>().persistence.store_dir().to_path_buf();
        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move { load_entry.load_from(&store_dir, &load_cwd) })
                .await
                .map_err(|err| tr!("agents.archive.failed_to_load_archived_chat", err));
            cx.update(|cx| {
                let result =
                    result.and_then(|stored| Self::connect_archived_chat(&cwd, &entry, stored, cx));
                match result {
                    Ok(ArchiveReturn::Dormant(session)) => {
                        Self::restore_dormant_archive(&cwd, &entry, session, Box::new(done), cx);
                    }
                    Ok(ArchiveReturn::Connecting(session)) => {
                        cx.update_global::<Self, _>(|reg, _| {
                            reg.session_index.insert(session.local_id, cwd.clone());
                            reg.archive_connections.insert(
                                session.local_id,
                                ArchiveConnection {
                                    cwd,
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
        mut stored: StoredChat,
        cx: &mut App,
    ) -> Result<ArchiveReturn, String> {
        let profiles = cx
            .try_global::<SharedAgentProfiles>()
            .map(|profiles| profiles.config.clone())
            .ok_or_else(|| String::from(tr!("agents.shared.agent_profiles_unavailable")))?;
        if !cx
            .try_global::<Self>()
            .is_some_and(|reg| reg.is_current_archive(cwd, entry))
            || !profiles.is_provider_enabled(stored.provider)
        {
            return Err(String::from(tr!(
                "agents.archive.archived_chat_is_no_longer_available"
            )));
        }
        profiles.leave_vanished_server_profile(&mut stored);
        if stored.target.is_some() {
            let id = cx.update_global::<Self, _>(|reg, _| {
                let id = reg.dormant_seq;
                reg.dormant_seq = id.saturating_add(1);
                id
            });
            return Ok(ArchiveReturn::Dormant(AgentSessionState::from_stored(
                id, stored, false,
            )));
        }
        let provider = stored.provider;
        let binary = SharedCliState::resolve_binary(provider, &profiles, cx)
            .ok_or_else(|| CLI_NOT_INSTALLED.format(&[("provider", &provider.display_name())]))?;
        let ChatProfile::Use(profile) =
            profiles.resolve_chat_profile(provider, stored.profile_id.as_deref())
        else {
            // Keep the chat's profile and session until the user picks another account.
            let local_id = cx.update_global::<Self, _>(|reg, _| {
                let id = reg.dormant_seq;
                reg.dormant_seq = id.saturating_add(1);
                id
            });
            let notice = missing_profile_notice(&profiles, provider, stored.profile_id.as_deref());
            let mut session = AgentSessionState::from_stored(local_id, stored, false);
            session.last_error = Some(notice);
            session.run_state = AgentRunState::Error;
            return Ok(ArchiveReturn::Dormant(session));
        };
        let profile = profile.map(|profile| profile.with_api_key_choice(stored.use_api_key));
        let mut spec = SessionLaunchSpec {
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
            access: creso_agents::SessionAccess::Interactive,
            extra_env: Vec::new(),
            restore_cwd: crate::host::chat_cwd_restore(cwd, &stored.cwd, &stored.title, cx),
            mcp_servers: Vec::new(),
            system_instructions: None,
        };
        let mcp = crate::host::attach(&mut spec, cwd, &stored.cwd, &stored.id, cx);
        let local_id = cx
            .update_global::<Self, _>(|reg, _| reg.hub.spawn_session(spec))
            .map_err(|err| {
                crate::host::revoke_chat(cwd, &stored.id, cx);
                tr!("agents.archive.failed_to_resume_archived_chat", err)
            })?;
        let mut session = AgentSessionState::from_stored(local_id, stored, true);
        session.apply_profile(profile.as_ref());
        session.set_mcp(mcp);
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
        session.opened_at_ms = unix_millis();
        let result = cx.update_global::<Self, _>(|reg, _| {
            let Some(rt) = reg.workspaces.get_mut(cwd) else {
                return Err(String::from(tr!(
                    "agents.archive.archived_chat_is_no_longer_available"
                )));
            };
            if !rt.chat_store.restore(entry, session.to_stored_chat(false)) {
                return Err(String::from(tr!(
                    "agents.archive.archived_chat_is_no_longer_available"
                )));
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

    /// Handles an event of a chat that is being restored. A pending connection becomes an
    /// active session only once the CLI confirms it is ready; until then its events only update
    /// the hidden session, and a request of the agent is shown in the archive.
    ///
    /// Returns the event when the normal active-session path should also process it.
    pub(super) fn handle_archive_event(
        cwd: &Path,
        local_id: LocalSessionId,
        event: AgentEvent,
        mode: ApprovalMode,
        now: Instant,
        cx: &mut App,
    ) -> Option<AgentEvent> {
        if matches!(event, AgentEvent::Connected { .. }) {
            return Self::finish_archive_connection(cwd, local_id, None, cx).then_some(event);
        }
        let step = cx.update_global::<Self, _>(|reg, _| {
            let connection = reg.archive_connections.get_mut(&local_id)?;
            Some(step_restore(&mut connection.session, event, mode, cwd, now))
        })?;
        match step {
            RestoreStep::Loading {
                prompt_changed,
                auto_answer,
            } => {
                if let Some((request_id, option_id)) = auto_answer {
                    let _ = cx
                        .global::<Self>()
                        .hub
                        .respond_permission(local_id, request_id, option_id);
                }
                if prompt_changed {
                    Self::notify_workspace_windows(cwd, cx);
                }
            }
            RestoreStep::Connected => {
                Self::finish_archive_connection(cwd, local_id, None, cx);
            }
            RestoreStep::Failed(message) => {
                Self::finish_archive_connection(cwd, local_id, Some(message), cx);
            }
        }
        None
    }

    /// Ends the pending connection `local_id`: moves its session into the chat list, or drops it
    /// and closes its agent on `failure`. Returns whether the chat was restored.
    fn finish_archive_connection(
        cwd: &Path,
        local_id: LocalSessionId,
        failure: Option<String>,
        cx: &mut App,
    ) -> bool {
        let finished = cx.update_global::<Self, _>(|reg, _| {
            let ArchiveConnection {
                entry,
                mut session,
                done,
                ..
            } = reg.archive_connections.remove(&local_id)?;
            session.opened_at_ms = unix_millis();
            let result = if let Some(err) = failure {
                Err(err)
            } else if let Some(rt) = reg.workspaces.get_mut(cwd)
                && rt.chat_store.restore(&entry, session.to_stored_chat(false))
            {
                rt.sessions.push(session);
                Ok(entry.id.clone())
            } else {
                Err(String::from(tr!(
                    "agents.archive.archived_chat_is_no_longer_available"
                )))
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

    /// The session id of the restoring chat `chat_id` in `cwd` once its agent was started.
    fn archive_connection_id(&self, cwd: &Path, chat_id: &str) -> Option<LocalSessionId> {
        self.archive_connections
            .iter()
            .find(|(_, connection)| connection.entry.id == chat_id && connection.cwd == cwd)
            .map(|(local_id, _)| *local_id)
    }

    /// Whether the agent of the restoring chat `chat_id` in `cwd` was started, so the restore
    /// can be stopped.
    pub fn is_archive_connecting(&self, cwd: &Path, chat_id: &str) -> bool {
        self.archive_connection_id(cwd, chat_id).is_some()
    }

    /// The hidden session of a chat that is being restored.
    pub fn restoring_session(&self, local_id: LocalSessionId) -> Option<&AgentSessionState> {
        self.archive_connections
            .get(&local_id)
            .map(|connection| &connection.session)
    }

    /// The request the agent of the restoring chat `chat_id` in `cwd` waits for, with the
    /// chat's session id to answer it.
    pub fn archive_restore_prompt(
        &self,
        cwd: &Path,
        chat_id: &str,
    ) -> Option<(LocalSessionId, RestorePrompt<'_>)> {
        let local_id = self.archive_connection_id(cwd, chat_id)?;
        let connection = self.archive_connections.get(&local_id)?;
        restore_prompt(&connection.session).map(|prompt| (local_id, prompt))
    }

    /// Clears the answered permission request of a restoring chat. Returns false when
    /// `local_id` is not being restored.
    pub(super) fn answer_archive_permission(
        &mut self,
        local_id: LocalSessionId,
        request_id: &str,
    ) -> bool {
        self.archive_connections
            .get_mut(&local_id)
            .map(|connection| answer_permission(&mut connection.session, request_id))
            .is_some()
    }

    /// Answers the pending plan of the restoring chat `local_id`.
    pub(super) fn respond_archive_plan(
        cwd: &Path,
        local_id: LocalSessionId,
        accepted: bool,
        reason: Option<String>,
        cx: &mut App,
    ) -> Result<(), AgentError> {
        let result = cx.update_global::<Self, _>(|reg, _| {
            let Some(request_id) =
                reg.archive_connections
                    .get_mut(&local_id)
                    .and_then(|connection| {
                        answer_plan(&mut connection.session, accepted, Instant::now())
                    })
            else {
                return Ok(());
            };
            reg.hub.respond_plan(local_id, request_id, accepted, reason)
        });
        Self::notify_workspace_windows(cwd, cx);
        result
    }

    /// Stops restoring the archived chat `chat_id`: drops an open request of its agent and
    /// closes the agent. The chat stays archived.
    pub fn cancel_archive_restore(cwd: &Path, chat_id: &str, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let cwd = normalize_workspace_path(cwd);
        if let Some(local_id) = cx.global::<Self>().archive_connection_id(&cwd, chat_id) {
            Self::finish_archive_connection(
                &cwd,
                local_id,
                Some(String::from(RESTORE_CANCELLED.text())),
                cx,
            );
        }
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
        let restored = result.is_ok();
        done(result, cx);
        if restored {
            Self::notify_archive_changed(cwd, cx);
        } else {
            Self::notify_workspace_windows(cwd, cx);
        }
        Self::evict_if_unused(cwd, cx);
    }

    /// Permanently deletes an archived chat from its workspace.
    pub fn delete_archived_chat(cwd: &Path, chat_id: &str, cx: &mut App) -> bool {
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
            Self::notify_archive_changed(&cwd, cx);
        }
        deleted
    }

    /// Permanently deletes the archived chats in `chat_ids`, skipping any being restored.
    /// Persists once and returns how many were removed.
    pub fn delete_archived_chats(cwd: &Path, chat_ids: &[String], cx: &mut App) -> usize {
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
            Self::notify_archive_changed(&cwd, cx);
        }
        deleted
    }
}
