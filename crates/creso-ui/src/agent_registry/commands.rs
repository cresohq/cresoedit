//! Unified domain commands executed against the global [`AgentRegistry`].
//!
//! Both desktop `CresoWorkspace` views and headless Remote Companion handlers call into these
//! methods so chat creation, prompting, approvals, model/option changes, archiving, and
//! subprocess parking behave identically with or without an open window.

use std::path::{Path, PathBuf};
use std::time::Instant;

use creso_agents::{
    AccountProfile, AgentRunState, ApprovalMode, ChatMessageRole, ContextAttachment,
    LocalSessionId, PlanDecision, ProviderId, SessionLaunchSpec, clamp_chat_title,
    format_account_switch_handoff, oneshot_low_effort_config,
};
use gpui_kit::{App, BorrowAppContext, WindowId};
use tracing::info;

use super::AgentRegistry;
use super::cli_cache::SharedCliState;
use super::runtime::normalize_workspace_path;
use crate::agent_panel::AgentSessionState;
use crate::app_state::SharedAgentProfiles;

/// Synthetic follow-up after the user accepts a Cursor plan.
pub(super) const PLAN_CONTINUE_PROMPT: &str = "The plan was approved. Continue executing it now toward completing the user's original request.";

/// Outcome returned when spawning a new chat session.
pub(crate) struct CreatedChat {
    pub(crate) local_id: LocalSessionId,
    pub(crate) chat_id: String,
}

impl AgentRegistry {
    /// Creates a new chat session in `cwd` (optionally replacing an unused active tab title and
    /// enqueuing an `initial_prompt`).
    pub(crate) fn create_chat(
        cwd: &Path,
        provider: ProviderId,
        profile_id: Option<&str>,
        model_id: Option<String>,
        initial_prompt: Option<&str>,
        reuse_title: Option<String>,
        cx: &mut App,
    ) -> Result<CreatedChat, String> {
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return Err(String::from("Agent registry unavailable."));
        }
        let profiles = cx.global::<SharedAgentProfiles>().config.clone();
        if !profiles.is_provider_enabled(provider) {
            return Err(format!(
                "{} is disabled — enable it in Settings → Agents.",
                provider.display_name()
            ));
        }
        let Some(binary) = SharedCliState::resolve_binary(provider, &profiles, cx) else {
            return Err(format!(
                "{} CLI is not installed yet — install it in Settings → Agents.",
                provider.display_name()
            ));
        };

        let canonical_cwd = normalize_workspace_path(cwd);
        let profile = profile_id
            .and_then(|id| profiles.profile_by_id(id))
            .or_else(|| profiles.active_profile(provider))
            .cloned();
        let initial_model = model_id.filter(|m| !m.trim().is_empty()).or_else(|| {
            profiles
                .preferred_model_for_workspace(&canonical_cwd, provider)
                .map(ToOwned::to_owned)
        });
        let initial_config = profiles.preferred_config_for_workspace(&canonical_cwd, provider);
        let approval_mode = profiles.approval_mode_for_workspace(&canonical_cwd);
        let spec = SessionLaunchSpec {
            provider,
            binary,
            profile: profile.clone(),
            cwd: canonical_cwd.clone(),
            resume_remote_id: None,
            initial_model: initial_model.clone(),
            initial_config,
            approval_mode,
            codex_network_access: profiles.codex_network_access,
            oneshot_text: false,
        };

        let created = cx.update_global::<Self, Result<CreatedChat, String>>(|reg, _| {
            let local_id = reg
                .hub
                .spawn_session(spec)
                .map_err(|err| format!("Failed to start {}: {err}", provider.display_name()))?;
            let runtime = reg.ensure_workspace_mut(&canonical_cwd, false);
            let chat_id = runtime.alloc_chat_id(provider);
            let title = reuse_title.unwrap_or_else(|| runtime.chat_store.next_chat_title());
            let mut state = AgentSessionState::new(
                local_id,
                chat_id.clone(),
                canonical_cwd.clone(),
                provider,
                profile.as_ref(),
                initial_model,
                title,
            );
            if let Some(prompt) = initial_prompt.map(str::trim).filter(|s| !s.is_empty()) {
                state.prompt_queue.enqueue(prompt.to_owned(), Vec::new());
            }
            runtime.sessions.push(state);
            reg.session_index.insert(local_id, canonical_cwd.clone());
            Ok(CreatedChat { local_id, chat_id })
        })?;

        info!(
            local_id = created.local_id,
            provider = %provider,
            cwd = %canonical_cwd.display(),
            "Spawned agent session in registry"
        );
        Self::ensure_working_timer_running(cx);
        Self::notify_workspace_windows(&canonical_cwd, cx);
        Ok(created)
    }

    /// Spawns a dock-hidden ephemeral session (e.g. AI commit message generation) owned by
    /// `owner_window`.
    pub(crate) fn spawn_ephemeral_session(
        cwd: &Path,
        owner_window: WindowId,
        provider: ProviderId,
        prompt: String,
        cx: &mut App,
    ) -> Result<LocalSessionId, String> {
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return Err(String::from("Agent registry unavailable."));
        }
        let profiles = cx.global::<SharedAgentProfiles>().config.clone();
        if !profiles.is_provider_enabled(provider) {
            return Err(format!(
                "{} is disabled — enable it in Settings → Agents.",
                provider.display_name()
            ));
        }
        let Some(binary) = SharedCliState::resolve_binary(provider, &profiles, cx) else {
            return Err(format!(
                "{} CLI is not installed yet — install it in Settings → Agents.",
                provider.display_name()
            ));
        };

        let canonical_cwd = normalize_workspace_path(cwd);
        let profile = profiles.active_profile(provider).cloned();
        let initial_config = oneshot_low_effort_config(std::collections::BTreeMap::new());
        let spec = SessionLaunchSpec {
            provider,
            binary,
            profile: profile.clone(),
            cwd: canonical_cwd.clone(),
            resume_remote_id: None,
            initial_model: None,
            initial_config,
            approval_mode: ApprovalMode::AutoApprove,
            codex_network_access: false,
            oneshot_text: true,
        };

        let local_id = cx.update_global::<Self, Result<LocalSessionId, String>>(|reg, _| {
            let local_id = reg
                .hub
                .spawn_session(spec)
                .map_err(|err| format!("Failed to start {}: {err}", provider.display_name()))?;
            let runtime = reg.ensure_workspace_mut(&canonical_cwd, false);
            let chat_id = runtime.alloc_chat_id(provider);
            let mut state = AgentSessionState::new(
                local_id,
                chat_id,
                canonical_cwd.clone(),
                provider,
                profile.as_ref(),
                None,
                String::from("Commit message"),
            );
            state.ephemeral = true;
            state.owner_window_id = Some(owner_window.as_u64());
            state.prompt_queue.enqueue(prompt, Vec::new());
            runtime.sessions.push(state);
            reg.session_index.insert(local_id, canonical_cwd.clone());
            Ok(local_id)
        })?;
        info!(local_id, provider = %provider, "Spawned ephemeral agent session");
        Self::notify_workspace_windows(&canonical_cwd, cx);
        Self::ensure_working_timer_running(cx);
        Ok(local_id)
    }

    /// Closes and removes a hidden ephemeral session without persisting it to the chat store.
    pub(crate) fn discard_ephemeral_session(local_id: LocalSessionId, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let cwd = cx.update_global::<Self, _>(|reg, _| {
            reg.hub.close_session(local_id);
            let cwd = reg.session_index.remove(&local_id);
            if let Some(ref path) = cwd
                && let Some(rt) = reg.workspaces.get_mut(path)
            {
                rt.sessions.retain(|s| s.local_id != local_id);
            }
            cwd
        });
        if let Some(cwd) = cwd {
            Self::evict_if_unused(&cwd, cx);
            Self::notify_workspace_windows(&cwd, cx);
        }
    }

    /// Ensures a dormant session is connected to a live CLI subprocess and returns its live
    /// `LocalSessionId`.
    pub(crate) fn ensure_session_connected(
        cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) -> LocalSessionId {
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return local_id;
        }
        Self::park_idle_subprocesses(Some(local_id), cx);

        let canonical_cwd = normalize_workspace_path(cwd);
        let profiles = cx.global::<SharedAgentProfiles>().config.clone();

        let connect_info = cx
            .global::<Self>()
            .workspaces
            .get(&canonical_cwd)
            .and_then(|rt| {
                let s = rt.session(local_id)?;
                if s.hub_connected || !profiles.is_provider_enabled(s.provider) {
                    return None;
                }
                Some((
                    s.provider,
                    s.profile_id.clone(),
                    s.cwd.clone(),
                    s.remote_session_id.clone(),
                    s.selected_model.clone(),
                    s.thought_config_overrides(),
                ))
            });

        let Some((
            provider,
            profile_id,
            session_cwd,
            resume_remote_id,
            initial_model,
            initial_config,
        )) = connect_info
        else {
            return local_id;
        };

        let Some(binary) = SharedCliState::resolve_binary(provider, &profiles, cx) else {
            Self::record_connect_error(
                &canonical_cwd,
                local_id,
                format!(
                    "{} CLI is not installed yet — install it in Settings → Agents.",
                    provider.display_name()
                ),
                cx,
            );
            return local_id;
        };

        let profile = profile_id
            .as_deref()
            .and_then(|id| profiles.profile_by_id(id))
            .or_else(|| profiles.active_profile(provider))
            .cloned();
        let merged_config = if initial_config.is_empty() {
            profiles.preferred_config_for_workspace(&session_cwd, provider)
        } else {
            initial_config
        };
        let approval_mode = profiles.approval_mode_for_workspace(&session_cwd);
        let spec = SessionLaunchSpec {
            provider,
            binary,
            profile: profile.clone(),
            cwd: session_cwd,
            resume_remote_id,
            initial_model,
            initial_config: merged_config,
            approval_mode,
            codex_network_access: profiles.codex_network_access,
            oneshot_text: false,
        };

        Self::spawn_reconnected_session(
            &canonical_cwd,
            local_id,
            provider,
            profile.as_ref(),
            spec,
            cx,
        )
    }

    fn record_connect_error(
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

    fn spawn_reconnected_session(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        provider: ProviderId,
        profile: Option<&AccountProfile>,
        spec: SessionLaunchSpec,
        cx: &mut App,
    ) -> LocalSessionId {
        let new_id = cx.update_global::<Self, _>(|reg, _| match reg.hub.spawn_session(spec) {
            Ok(live_id) => {
                if let Some(rt) = reg.workspaces.get_mut(canonical_cwd)
                    && let Some(s) = rt.session_mut(local_id)
                {
                    s.local_id = live_id;
                    s.apply_profile(profile);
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
                if let Some(rt) = reg.workspaces.get_mut(canonical_cwd)
                    && let Some(s) = rt.session_mut(local_id)
                {
                    s.last_error = Some(format!(
                        "Failed to reconnect {}: {err}",
                        provider.display_name()
                    ));
                    s.run_state = AgentRunState::Error;
                }
                local_id
            }
        });

        Self::ensure_working_timer_running(cx);
        Self::notify_workspace_windows(canonical_cwd, cx);
        new_id
    }

    /// Dispatches a prompt immediately on a connected live session.
    pub(crate) fn dispatch_prompt_now(
        cwd: &Path,
        local_id: LocalSessionId,
        prompt: &str,
        attachments: &[ContextAttachment],
        cx: &mut App,
    ) -> bool {
        if !cx.has_global::<Self>() {
            return false;
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        let (ok, chat_id) = cx.update_global::<Self, _>(|reg, cx| {
            let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) else {
                return (false, None);
            };
            let Some(s) = rt.session_mut(local_id) else {
                return (false, None);
            };
            if s.supports_images == Some(false) && attachments.iter().any(|a| a.image.is_some()) {
                s.last_error = Some(String::from(
                    "This agent does not accept image attachments.",
                ));
                return (false, None);
            }
            // Seed the new CLI thread after an account switch; keep the UI timeline on the short
            // user prompt so the handoff blob is not duplicated in chat history.
            let wire_prompt = if s.needs_history_handoff {
                format_account_switch_handoff(s.messages.iter().map(AsRef::as_ref), prompt)
            } else {
                prompt.to_owned()
            };
            let send_res = reg
                .hub
                .send_prompt(local_id, wire_prompt, attachments.to_vec());
            let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) else {
                return (false, None);
            };
            let Some(s) = rt.session_mut(local_id) else {
                return (false, None);
            };
            if let Err(err) = send_res {
                s.run_state = AgentRunState::Error;
                s.turn_started_at = None;
                s.last_error = Some(err.to_string());
                return (false, None);
            }
            s.needs_history_handoff = false;
            s.push_message(
                ChatMessageRole::User,
                prompt.to_owned(),
                attachments.to_vec(),
                false,
            );
            s.run_state = AgentRunState::Working;
            s.turn_started_at = Some(Instant::now());
            s.last_turn_duration = None;
            s.text_needs_break = false;
            s.last_error = None;
            let chat_id = s.chat_id.clone();
            reg.persist_live_session_inner(&canonical_cwd, local_id, cx);
            (true, Some(chat_id))
        });

        if ok {
            Self::ensure_working_timer_running(cx);
            if let Some(chat_id) = chat_id {
                Self::pin_windows_timeline_to_bottom(&canonical_cwd, &chat_id, cx);
            }
        }
        Self::notify_workspace_windows(&canonical_cwd, cx);
        ok
    }

    /// Cancels the active turn on `local_id`.
    pub(crate) fn cancel_turn(
        cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) -> Result<(), creso_agents::AgentError> {
        if !cx.has_global::<Self>() {
            return Ok(());
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        let res = cx.global::<Self>().hub.cancel_turn(local_id);
        Self::notify_workspace_windows(&canonical_cwd, cx);
        res
    }

    /// Answers a pending permission prompt on `local_id`.
    pub(crate) fn respond_permission(
        cwd: &Path,
        local_id: LocalSessionId,
        request_id: String,
        option_id: String,
        cx: &mut App,
    ) -> Result<(), creso_agents::AgentError> {
        if !cx.has_global::<Self>() {
            return Ok(());
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        let res = cx.update_global::<Self, _>(|reg, _| {
            if let Some(rt) = reg.workspaces.get_mut(&canonical_cwd)
                && let Some(s) = rt.session_mut(local_id)
            {
                s.pending_permission = None;
                s.run_state = AgentRunState::Working;
            }
            reg.hub.respond_permission(local_id, request_id, option_id)
        });
        Self::notify_workspace_windows(&canonical_cwd, cx);
        res
    }

    /// Accepts or rejects a pending Cursor plan (`cursor/create_plan`).
    pub(crate) fn respond_plan(
        cwd: &Path,
        local_id: LocalSessionId,
        accepted: bool,
        reason: Option<String>,
        cx: &mut App,
    ) -> Result<(), creso_agents::AgentError> {
        if !cx.has_global::<Self>() {
            return Ok(());
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        let request_id = cx
            .global::<Self>()
            .workspaces
            .get(&canonical_cwd)
            .and_then(|rt| rt.session(local_id))
            .and_then(|s| s.pending_plan.as_ref())
            .map(|p| p.request_id.clone());
        let Some(request_id) = request_id else {
            return Ok(());
        };
        let decision = if accepted {
            PlanDecision::Accepted
        } else {
            PlanDecision::Rejected
        };

        let (start_continue_now, send_res) = cx.update_global::<Self, _>(|reg, cx| {
            let start_continue_now = reg
                .workspaces
                .get_mut(&canonical_cwd)
                .and_then(|rt| rt.session_mut(local_id))
                .is_some_and(|s| s.finish_plan_review(&request_id, decision, Instant::now()));
            let send_res = reg.hub.respond_plan(local_id, request_id, accepted, reason);
            if accepted {
                let has_mode = reg
                    .workspaces
                    .get(&canonical_cwd)
                    .and_then(|rt| rt.session(local_id))
                    .is_some_and(|s| s.config_options.iter().any(|opt| opt.id == "mode"));
                if has_mode {
                    if let Some(rt) = reg.workspaces.get_mut(&canonical_cwd)
                        && let Some(s) = rt.session_mut(local_id)
                        && let Some(opt) = s.config_options.iter_mut().find(|opt| opt.id == "mode")
                    {
                        opt.current_value = String::from("agent");
                    }
                    let _ = reg.hub.set_config_option(
                        local_id,
                        String::from("mode"),
                        String::from("agent"),
                    );
                }
            }
            reg.persist_live_session_inner(&canonical_cwd, local_id, cx);
            (start_continue_now, send_res)
        });

        if accepted {
            if start_continue_now {
                let _ = Self::dispatch_plan_continue_if_needed(&canonical_cwd, local_id, cx);
            }
        } else {
            Self::continue_prompt_queue(&canonical_cwd, local_id, None, cx);
        }
        Self::notify_workspace_windows(&canonical_cwd, cx);
        send_res
    }

    /// Sends the synthetic Cursor plan execution prompt if the planning turn already ended.
    pub(super) fn dispatch_plan_continue_if_needed(
        cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) -> bool {
        if !cx.has_global::<Self>() {
            return false;
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        let should_continue = cx.update_global::<Self, _>(|reg, _| {
            reg.workspaces
                .get_mut(&canonical_cwd)
                .and_then(|rt| rt.session_mut(local_id))
                .is_some_and(AgentSessionState::take_plan_continue)
        });
        if !should_continue {
            return false;
        }
        Self::dispatch_prompt_now(&canonical_cwd, local_id, PLAN_CONTINUE_PROMPT, &[], cx)
    }

    /// Applies a runtime configuration option (model, effort, mode) and remembers workspace
    /// defaults.
    pub(crate) fn set_config_option(
        cwd: &Path,
        local_id: LocalSessionId,
        option_id: String,
        value: String,
        cx: &mut App,
    ) -> Result<(), creso_agents::AgentError> {
        if !cx.has_global::<Self>() {
            return Ok(());
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        let (is_model, is_thought, provider, session_cwd) =
            cx.update_global::<Self, _>(|reg, _| {
                let mut is_model = option_id == "model";
                let mut is_thought = false;
                let mut provider = None;
                let mut session_cwd = canonical_cwd.clone();
                if let Some(rt) = reg.workspaces.get_mut(&canonical_cwd)
                    && let Some(s) = rt.session_mut(local_id)
                {
                    provider = Some(s.provider);
                    session_cwd.clone_from(&s.cwd);
                    if let Some(opt) = s.config_options.iter_mut().find(|opt| opt.id == option_id) {
                        opt.current_value.clone_from(&value);
                        is_model = opt.is_model_option();
                        is_thought = opt.is_thought_option();
                    }
                    if is_model {
                        s.selected_model = Some(value.clone());
                    }
                }
                (is_model, is_thought, provider, session_cwd)
            });

        if let Some(provider) = provider
            && cx.has_global::<SharedAgentProfiles>()
        {
            let mut updated_cfg = cx.global::<SharedAgentProfiles>().config.clone();
            if is_model {
                updated_cfg.set_preferred_model_for_workspace(
                    &session_cwd,
                    provider,
                    value.clone(),
                );
                cx.update_global::<SharedAgentProfiles, _>(|shared, _| {
                    shared.persist(updated_cfg);
                });
            } else if is_thought {
                updated_cfg.set_preferred_config_for_workspace(
                    &session_cwd,
                    provider,
                    option_id.clone(),
                    value.clone(),
                );
                cx.update_global::<SharedAgentProfiles, _>(|shared, _| {
                    shared.persist(updated_cfg);
                });
            }
        }

        let res = cx.update_global::<Self, _>(|reg, cx| {
            let res = reg.hub.set_config_option(local_id, option_id, value);
            if is_model {
                reg.persist_live_session_inner(&canonical_cwd, local_id, cx);
            }
            res
        });
        Self::notify_workspace_windows(&canonical_cwd, cx);
        res
    }

    /// Renames a live chat session and updates `chat_store`.
    pub(crate) fn rename_chat(
        cwd: &Path,
        local_id: LocalSessionId,
        raw_title: &str,
        cx: &mut App,
    ) -> bool {
        if !cx.has_global::<Self>() {
            return false;
        }
        let title = clamp_chat_title(raw_title);
        if title.is_empty() {
            return false;
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        let renamed = cx.update_global::<Self, _>(|reg, cx| {
            let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) else {
                return false;
            };
            let Some(s) = rt.session_mut(local_id) else {
                return false;
            };
            s.title.clone_from(&title);
            s.title_locked = true;
            let chat_id = s.chat_id.clone();
            let ephemeral = s.ephemeral;
            let has_messages = !s.messages.is_empty();
            let stored_copy = s.to_stored_chat(false);

            let already_stored = rt.chat_store.chats.iter().any(|c| c.id == chat_id);
            if !ephemeral && (has_messages || already_stored) {
                if !rt.chat_store.rename(&chat_id, &title) {
                    rt.chat_store.upsert(stored_copy);
                }
                let snapshot = rt.chat_store.take_persist_snapshot();
                reg.persistence
                    .persist_async(canonical_cwd.clone(), snapshot, cx);
            }
            true
        });
        if renamed {
            Self::notify_workspace_windows(&canonical_cwd, cx);
        }
        renamed
    }

    /// Archives an active chat session, closes its subprocess, and persists the store.
    ///
    /// Returns the archived chat title if non-empty history was archived.
    pub(crate) fn archive_session(
        cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) -> Option<String> {
        if !cx.has_global::<Self>() {
            return None;
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        let archived_title = cx.update_global::<Self, _>(|reg, cx| {
            let rt = reg.workspaces.get_mut(&canonical_cwd)?;
            if rt.session(local_id).is_some_and(|s| s.rewinding) {
                return None;
            }
            let archived_title = rt.session(local_id).and_then(|s| {
                let stored = s.to_stored_chat(true);
                let title = stored.title.clone();
                if stored.messages.is_empty() {
                    None
                } else {
                    Some((stored, title))
                }
            });
            let result_title = if let Some((stored, title)) = archived_title {
                rt.chat_store.upsert(stored);
                let snapshot = rt.chat_store.take_persist_snapshot();
                reg.persistence
                    .persist_async(canonical_cwd.clone(), snapshot, cx);
                Some(title)
            } else {
                None
            };
            reg.hub.close_session(local_id);
            reg.session_index.remove(&local_id);
            if let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) {
                rt.sessions.retain(|s| s.local_id != local_id);
            }
            result_title
        });
        Self::evict_if_unused(&canonical_cwd, cx);
        Self::notify_workspace_windows(&canonical_cwd, cx);
        archived_title
    }

    /// Restores an archived chat in `cwd`, reconnects its CLI subprocess, and returns its new
    /// `LocalSessionId`.
    pub(crate) fn restore_archived_chat(
        cwd: &Path,
        chat_id: &str,
        cx: &mut App,
    ) -> Result<(LocalSessionId, String), String> {
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return Err(String::from("Agent registry unavailable."));
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        let profiles = cx.global::<SharedAgentProfiles>().config.clone();

        let stored = cx.update_global::<Self, _>(|reg, _| {
            let rt = reg.workspaces.get_mut(&canonical_cwd)?;
            if !rt
                .visible_archived_chats(&profiles)
                .any(|chat| chat.id == chat_id)
            {
                return None;
            }
            rt.chat_store.unarchive(chat_id)
        });
        let Some(stored) = stored else {
            return Err(String::from("Archived chat not found."));
        };

        let provider = stored.provider;
        let Some(binary) = SharedCliState::resolve_binary(provider, &profiles, cx) else {
            cx.update_global::<Self, _>(|reg, _| {
                if let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) {
                    rt.chat_store.archive(chat_id);
                }
            });
            return Err(format!(
                "{} CLI is not installed yet.",
                provider.display_name()
            ));
        };

        let profile = stored
            .profile_id
            .as_deref()
            .and_then(|id| profiles.profile_by_id(id))
            .or_else(|| profiles.active_profile(provider))
            .cloned();
        let approval_mode = profiles.approval_mode_for_workspace(&stored.cwd);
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
            approval_mode,
            codex_network_access: profiles.codex_network_access,
            oneshot_text: false,
        };

        let restored_id = stored.id.clone();
        let res = cx.update_global::<Self, _>(|reg, cx| match reg.hub.spawn_session(spec) {
            Ok(local_id) => {
                let mut state = AgentSessionState::from_stored(local_id, stored, true);
                state.apply_profile(profile.as_ref());
                if let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) {
                    rt.sessions.push(state);
                    let snapshot = rt.chat_store.take_persist_snapshot();
                    reg.persistence
                        .persist_async(canonical_cwd.clone(), snapshot, cx);
                }
                reg.session_index.insert(local_id, canonical_cwd.clone());
                Ok((local_id, restored_id))
            }
            Err(err) => {
                if let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) {
                    rt.chat_store.archive(chat_id);
                }
                Err(format!("Failed to resume archived chat: {err}"))
            }
        })?;

        Self::ensure_working_timer_running(cx);
        Self::notify_workspace_windows(&canonical_cwd, cx);
        Ok(res)
    }

    /// Permanently deletes an archived chat from `cwd`'s chat store.
    pub(crate) fn delete_archived_chat(cwd: &Path, chat_id: &str, cx: &mut App) -> bool {
        if !cx.has_global::<Self>() {
            return false;
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        let deleted = cx.update_global::<Self, _>(|reg, cx| {
            let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) else {
                return false;
            };
            if rt.chat_store.delete_permanently(chat_id) {
                let snapshot = rt.chat_store.take_persist_snapshot();
                reg.persistence
                    .persist_async(canonical_cwd.clone(), snapshot, cx);
                true
            } else {
                false
            }
        });
        if deleted {
            Self::notify_workspace_windows(&canonical_cwd, cx);
        }
        deleted
    }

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
                reg.hub.close_session(local_id);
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
