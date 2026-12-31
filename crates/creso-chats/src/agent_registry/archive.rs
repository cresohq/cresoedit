//! Background archive reads and CLI reconnects shared by desktop and Remote Companion.

use crate::words::ChatError;
use std::path::{Path, PathBuf};

use crate::context::{Clock, Cx};
use crate::tools::Tools;
use creso_agents::chat_files::SavedChat;
use creso_agents::{
    AgentEvent, AgentProfilesConfig, AgentRunState, ArchivedChat, ChatProfile, LocalSessionId,
    SessionLaunchSpec,
};
use creso_chats_client::protocol::RestoringChat;
use creso_core::clock::unix_millis;

use super::archive_restore::{
    RestorePrompt, RestoreStep, answer_permission, answer_plan, restore_prompt, step_restore,
};
use super::delegation::RunHost;
use super::reconnect::missing_profile_notice;
use super::{AgentRegistry, SharedCliState, normalize_workspace_path};
use crate::agent_panel::AgentSessionState;

type RestoreCallback = Box<dyn FnOnce(Result<String, ChatError>, &mut Cx<'_>)>;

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
    pub fn archive_session(
        cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut Cx<'_>,
    ) -> Option<String> {
        Self::archive_sessions(cwd, &[local_id], cx).pop()
    }

    /// Archives several chats: saves every one with messages and closes
    /// their sessions. Rewinding chats are skipped; nothing happens until the store has
    /// loaded. Returns the titles of the chats that went into the archive.
    pub fn archive_sessions(
        cwd: &Path,
        local_ids: &[LocalSessionId],
        cx: &mut Cx<'_>,
    ) -> Vec<String> {
        if !cx.has_global::<Self>() || local_ids.is_empty() {
            return Vec::new();
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        for &local_id in local_ids {
            // Clear any waiting continue first so non-Pilot turn watchers fire on close.
            Self::clear_usage_limit_continue(&canonical_cwd, local_id, cx);
            let closed = Some(ChatError::ChatClosed);
            Self::fire_turn_watcher(&canonical_cwd, local_id, closed, false, cx);
        }
        let archived_titles = cx.update_global::<Self, _>(|reg, cx| {
            let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) else {
                return Vec::new();
            };
            if !rt.can_save() {
                return Vec::new();
            }
            let archivable: Vec<LocalSessionId> = local_ids
                .iter()
                .copied()
                .filter(|&id| !rt.session(id).is_some_and(|s| s.rewinding))
                .collect();
            let mut titles = Vec::new();
            let mut archived_chat_ids = Vec::new();
            let mut archived = Vec::new();
            for &local_id in &archivable {
                let Some(chat_id) = rt.session(local_id).map(|s| s.chat_id.clone()) else {
                    continue;
                };
                archived_chat_ids.push(chat_id);
                archived.extend(rt.take_archive(local_id, reg.persistence.dir()));
            }
            for chat_id in archived_chat_ids {
                Tools::revoke_chat(&canonical_cwd, &chat_id, cx);
            }
            for (chat, settled) in archived {
                titles.push(chat.title.clone());
                reg.persistence.save(&canonical_cwd, chat, settled, cx);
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
        archived_titles
    }

    /// Loads a single archive entry, then reconnects it before moving it into the active store.
    pub fn restore_archived_chat(
        cwd: &Path,
        chat_id: &str,
        cx: &mut Cx<'_>,
        done: impl FnOnce(Result<String, ChatError>, &mut Cx<'_>) + 'static,
    ) {
        let cwd = normalize_workspace_path(cwd);
        let Some(profiles) = cx.profiles().cloned() else {
            done(Err(ChatError::RegistryUnavailable), cx);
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
            done(Err(ChatError::ArchivedChatNotFound), cx);
            return;
        };

        let started = cx.update_global::<Self, _>(|reg, _| {
            reg.workspaces
                .get_mut(&cwd)
                .is_some_and(|rt| rt.restoring_chats.insert(entry.id.clone()))
        });
        if !started {
            done(Err(ChatError::AlreadyRestoring), cx);
            return;
        }

        let load_entry = entry.clone();
        // It may be on its way into the archive still.
        let saved = cx.global::<Self>().persistence.settle(cwd.clone(), cx);
        cx.spawn(async move |cx| {
            if let Err(error) = saved.await {
                tracing::warn!(%error, "Restoring a chat while others are not saved");
            }
            let result = cx
                .background_executor()
                .spawn(async move { load_entry.load() })
                .await
                .map_err(|err| ChatError::ArchiveUnreadable(err.to_string()));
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
        mut saved: SavedChat,
        cx: &mut Cx<'_>,
    ) -> Result<ArchiveReturn, ChatError> {
        let profiles = cx
            .profiles()
            .cloned()
            .ok_or(ChatError::ProfilesUnavailable)?;
        if !cx
            .try_global::<Self>()
            .is_some_and(|reg| reg.is_current_archive(cwd, entry))
            || (saved.chat.imported_from.is_none()
                && !profiles.is_provider_enabled(saved.chat.provider))
        {
            return Err(ChatError::ArchivedChatGone);
        }
        profiles.leave_vanished_server_profile(&mut saved.chat);
        prepare_imported_chat_for_restore(&mut saved.chat, &profiles, cx)?;
        let stored = &saved.chat;
        if stored.target.is_some() {
            let id = cx.update_global::<Self, _>(|reg, _| {
                let id = reg.dormant_seq;
                reg.dormant_seq = id.saturating_add(1);
                id
            });
            let session = AgentSessionState::from_saved(id, saved);
            return Ok(ArchiveReturn::Dormant(session));
        }
        let provider = stored.provider;
        let binary = SharedCliState::resolve_binary(provider, &profiles, cx)
            .ok_or(ChatError::CliNotInstalled(provider))?;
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
            let mut session = AgentSessionState::from_saved(local_id, saved);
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
            approval_mode: stored
                .approval
                .unwrap_or_else(|| profiles.approval_mode_for_workspace(cwd)),
            codex_network_access: profiles.codex_network_access,
            oneshot_text: false,
            access: creso_agents::SessionAccess::Interactive,
            extra_env: cx.editor_environment(cwd),
            restore_cwd: crate::editors::restore_cwd(cwd, &stored.cwd, &stored.title, cx),
            mcp_servers: Vec::new(),
            system_instructions: None,
            prompt_suggestions: Self::asks_for_suggestions(provider, cx),
        };
        let mcp = crate::editors::attach(&mut spec, cwd, &stored.cwd, &stored.id, cx);
        let launched_suggestions = spec.prompt_suggestions;
        let local_id = cx
            .update_global::<Self, _>(|reg, _| reg.hub.spawn_session(spec))
            .map_err(|err| {
                Tools::revoke_chat(cwd, &stored.id, cx);
                ChatError::ArchiveStartFailed(err.to_string())
            })?;
        let mut session = AgentSessionState::from_saved(local_id, saved);
        session.hub_connected = true;
        session.run_state = AgentRunState::Connecting;
        session.apply_profile(profile.as_ref());
        session.set_mcp(mcp);
        session.prompt_suggestions.launched_enabled = launched_suggestions;
        Ok(ArchiveReturn::Connecting(session))
    }

    fn restore_dormant_archive(
        cwd: &PathBuf,
        entry: &ArchivedChat,
        mut session: AgentSessionState,
        done: RestoreCallback,
        cx: &mut Cx<'_>,
    ) {
        // A restored chat counts as opened when it joins the list, so the sidebar lists it first.
        session.opened_at_ms = unix_millis();
        let result = cx.update_global::<Self, _>(|reg, cx| {
            let Some(rt) = reg.workspaces.get_mut(cwd) else {
                return Err(ChatError::ArchivedChatGone);
            };
            if !rt.saved.leave_archive(&entry.id) {
                return Err(ChatError::ArchivedChatGone);
            }
            let local_id = session.local_id;
            reg.session_index.insert(local_id, cwd.clone());
            rt.sessions.push(session);
            reg.persist_live_session_inner(cwd, local_id, cx);
            Ok(entry.id.clone())
        });
        Self::finish_archive_restore(cwd, &entry.id, result, done, cx);
    }

    fn is_current_archive(&self, cwd: &Path, entry: &ArchivedChat) -> bool {
        self.workspaces
            .get(cwd)
            .and_then(|rt| rt.saved.archived_chat(&entry.id))
            .is_some_and(|current| current == entry)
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
        profiles: &AgentProfilesConfig,
        clock: Clock,
        cx: &mut Cx<'_>,
    ) -> Option<AgentEvent> {
        if matches!(event, AgentEvent::Connected { .. }) {
            return Self::finish_archive_connection(cwd, local_id, None, cx).then_some(event);
        }
        let step = cx.update_global::<Self, _>(|reg, _| {
            let connection = reg.archive_connections.get_mut(&local_id)?;
            let mode = connection.session.approval_mode(cwd, profiles);
            Some(step_restore(
                &mut connection.session,
                event,
                mode,
                cwd,
                clock,
            ))
        })?;
        match step {
            RestoreStep::Loading { auto_answer } => {
                if let Some((request_id, option_id)) = auto_answer {
                    let _ = cx
                        .global::<Self>()
                        .hub
                        .respond_permission(local_id, request_id, option_id);
                }
            }
            RestoreStep::Connected => {
                Self::finish_archive_connection(cwd, local_id, None, cx);
            }
            RestoreStep::Failed(error) => {
                Self::finish_archive_connection(cwd, local_id, Some(error), cx);
            }
        }
        None
    }

    /// Ends the pending connection `local_id`: moves its session into the chat list, or drops it
    /// and closes its agent on `failure`. Returns whether the chat was restored.
    fn finish_archive_connection(
        cwd: &Path,
        local_id: LocalSessionId,
        failure: Option<ChatError>,
        cx: &mut Cx<'_>,
    ) -> bool {
        let finished = cx.update_global::<Self, _>(|reg, cx| {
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
                && rt.saved.leave_archive(&entry.id)
            {
                rt.sessions.push(session);
                reg.persist_live_session_inner(cwd, local_id, cx);
                Ok(entry.id.clone())
            } else {
                Err(ChatError::ArchivedChatGone)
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
    pub(crate) fn archive_connection_id(
        &self,
        cwd: &Path,
        chat_id: &str,
    ) -> Option<LocalSessionId> {
        self.archive_connections
            .iter()
            .find(|(_, connection)| connection.entry.id == chat_id && connection.cwd == cwd)
            .map(|(local_id, _)| *local_id)
    }

    /// The archived chats of `runtime` that are being opened.
    pub(crate) fn restoring(&self, runtime: &super::WorkspaceAgentRuntime) -> Vec<RestoringChat> {
        let mut chats: Vec<_> = runtime
            .restoring_chats
            .iter()
            .map(|chat_id| {
                let connection = self
                    .archive_connection_id(&runtime.root_path, chat_id)
                    .and_then(|id| self.archive_connections.get(&id));
                let prompt = connection.and_then(|connection| restore_prompt(&connection.session));
                RestoringChat {
                    chat_id: chat_id.clone(),
                    connecting: connection.is_some(),
                    permission: match prompt {
                        Some(RestorePrompt::Permission(request)) => Some(request.clone()),
                        _ => None,
                    },
                    plan: match prompt {
                        Some(RestorePrompt::Plan(plan)) => Some(plan.clone()),
                        _ => None,
                    },
                }
            })
            .collect();
        chats.sort_by(|a, b| a.chat_id.cmp(&b.chat_id));
        chats
    }

    /// Clears the answered permission request of a restoring chat. Returns whether the request
    /// was open, or `None` when `local_id` is not being restored.
    pub(super) fn answer_archive_permission(
        &mut self,
        local_id: LocalSessionId,
        request_id: &str,
    ) -> Option<bool> {
        self.archive_connections
            .get_mut(&local_id)
            .map(|connection| answer_permission(&mut connection.session, request_id))
    }

    /// Answers plan `request_id` of the restoring chat `local_id`.
    pub(super) fn respond_archive_plan(
        local_id: LocalSessionId,
        request_id: &str,
        accepted: bool,
        reason: Option<String>,
        cx: &mut Cx<'_>,
    ) -> Result<(), ChatError> {
        let now = cx.now();
        cx.update_global::<Self, _>(|reg, _| {
            let open = reg
                .archive_connections
                .get_mut(&local_id)
                .is_some_and(|chat| answer_plan(&mut chat.session, request_id, accepted, now));
            if !open {
                return Err(ChatError::AlreadyAnswered);
            }
            reg.hub
                .respond_plan(local_id, request_id.to_owned(), accepted, reason)
                .map_err(ChatError::from)
        })
    }

    /// Stops restoring the archived chat `chat_id`: drops an open request of its agent and
    /// closes the agent. The chat stays archived.
    pub fn cancel_archive_restore(cwd: &Path, chat_id: &str, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let cwd = normalize_workspace_path(cwd);
        if let Some(local_id) = cx.global::<Self>().archive_connection_id(&cwd, chat_id) {
            Self::finish_archive_connection(&cwd, local_id, Some(ChatError::RestoreCancelled), cx);
        }
    }

    fn finish_archive_restore(
        cwd: &PathBuf,
        chat_id: &str,
        result: Result<String, ChatError>,
        done: RestoreCallback,
        cx: &mut Cx<'_>,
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
        Self::evict_if_unused(cwd, cx);
    }

    /// Permanently deletes an archived chat from its workspace.
    pub fn delete_archived_chat(cwd: &Path, chat_id: &str, cx: &mut Cx<'_>) -> bool {
        Self::delete_archived_chats(cwd, &[chat_id.to_owned()], cx) > 0
    }

    /// Permanently deletes the archived chats in `chat_ids`, skipping any being restored.
    /// Returns how many were removed.
    pub fn delete_archived_chats(cwd: &Path, chat_ids: &[String], cx: &mut Cx<'_>) -> usize {
        if !cx.has_global::<Self>() || chat_ids.is_empty() {
            return 0;
        }
        let cwd = normalize_workspace_path(cwd);
        cx.update_global::<Self, _>(|reg, cx| {
            let Some(rt) = reg.workspaces.get_mut(&cwd) else {
                return 0;
            };
            let mut deleted = 0_usize;
            for chat_id in chat_ids {
                if !rt.restoring_chats.contains(chat_id) && rt.saved.leave_archive(chat_id) {
                    reg.persistence.delete(&cwd, chat_id, cx);
                    deleted = deleted.saturating_add(1);
                }
            }
            deleted
        })
    }
}

fn prepare_imported_chat_for_restore(
    chat: &mut creso_agents::StoredChat,
    profiles: &creso_agents::AgentProfilesConfig,
    cx: &Cx<'_>,
) -> Result<(), ChatError> {
    if chat.imported_from.is_none()
        || !chat.needs_history_handoff
        || chat.remote_session_id.is_some()
        || chat.previous_remote_session_id.is_some()
    {
        return Ok(());
    }
    let current_usable = profiles.is_provider_enabled(chat.provider)
        && SharedCliState::resolve_binary(chat.provider, profiles, cx).is_some();
    if !current_usable {
        let enabled: Vec<_> = profiles.enabled_providers().collect();
        let fallback = enabled
            .iter()
            .copied()
            .find(|&p| SharedCliState::resolve_binary(p, profiles, cx).is_some())
            .or_else(|| enabled.first().copied());
        match fallback {
            Some(provider) => {
                chat.provider = provider;
                chat.profile_id = None;
                chat.model_id = None;
                chat.remote_session_id = None;
                chat.needs_history_handoff = true;
            }
            None => return Err(ChatError::ProviderDisabled(chat.provider)),
        }
    }
    // Freshly imported chats never resume an external tool's session; once continued in
    // CresoEdit they have their own `remote_session_id`.
    if chat.remote_session_id.is_none() {
        chat.needs_history_handoff = true;
    }
    Ok(())
}
