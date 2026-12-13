//! Unified domain commands executed against the global [`AgentRegistry`].
//!
//! Both desktop `CresoWorkspace` views and headless Remote Companion handlers call into these
//! methods so chat creation, prompting, approvals, model/option changes, archiving, and
//! subprocess parking behave identically with or without an open window.

use std::path::{Path, PathBuf};
use std::time::Instant;

use creso_agents::{
    AgentRunState, ApprovalMode, ChatMessageRole, ChatProfile, ContextAttachment, LocalSessionId,
    PlanDecision, ProviderId, SessionLaunchSpec, clamp_chat_title, format_history_handoff,
};
use gpui_kit::{App, BorrowAppContext};
use tracing::info;

use super::AgentRegistry;
use super::chat_start::{ChatStart, start_config};
use super::cli_cache::SharedCliState;
use super::reconnect::missing_profile_notice;
use super::runtime::normalize_workspace_path;
use crate::agent_panel::AgentSessionState;
use crate::app_state::SharedAgentProfiles;
use crate::environments::agent_launch_env;
use crate::pilot::ModelCatalog;

/// Synthetic follow-up after the user accepts a Cursor plan.
pub(super) const PLAN_CONTINUE_PROMPT: &str = "The plan was approved. Continue executing it now toward completing the user's original request.";

/// Outcome returned when spawning a new chat session.
pub(crate) struct CreatedChat {
    pub(crate) local_id: LocalSessionId,
    pub(crate) chat_id: String,
}

impl AgentRegistry {
    /// Creates a new chat session in `cwd` with the `start` model and thinking level (optionally
    /// replacing an unused active tab title and enqueuing an `initial_prompt`).
    pub(crate) fn create_chat(
        cwd: &Path,
        provider: ProviderId,
        profile_id: Option<&str>,
        start: ChatStart,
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
        let initial_model = start.model.filter(|m| !m.trim().is_empty()).or_else(|| {
            profiles
                .preferred_model_for_workspace(&canonical_cwd, provider)
                .map(ToOwned::to_owned)
        });
        let mut initial_config = profiles.preferred_config_for_workspace(&canonical_cwd, provider);
        if let Some(thinking) = &start.thinking {
            let known = ModelCatalog::thought_options(provider, initial_model.as_deref(), cx);
            initial_config = start_config(initial_config, Some(thinking), &known);
        }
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
            unattended: false,
            extra_env: agent_launch_env(cx, &canonical_cwd, &[]),
            restore_cwd: None,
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
                let restore_cwd =
                    crate::pilot::chat_cwd_restore(&canonical_cwd, &s.cwd, &s.title, cx);
                Some((
                    (s.provider, s.profile_id.clone(), s.cwd.clone(), restore_cwd),
                    s.remote_session_id.clone(),
                    s.selected_model.clone(),
                    s.thought_config_overrides(),
                    (s.full_auto, s.run_env.clone()),
                ))
            });

        let Some((
            (provider, profile_id, session_cwd, restore_cwd),
            resume_remote_id,
            initial_model,
            initial_config,
            (full_auto, extra_env),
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

        // Another account would start a different conversation; let the user pick one.
        let ChatProfile::Use(profile) =
            profiles.resolve_chat_profile(provider, profile_id.as_deref())
        else {
            Self::record_connect_error(&canonical_cwd, local_id, missing_profile_notice(), cx);
            return local_id;
        };
        let profile = profile.cloned();
        let merged_config = if initial_config.is_empty() {
            profiles.preferred_config_for_workspace(&session_cwd, provider)
        } else {
            initial_config
        };
        let approval_mode = if full_auto {
            ApprovalMode::AutoApprove
        } else {
            profiles.approval_mode_for_workspace(&session_cwd)
        };
        let spec = SessionLaunchSpec {
            provider,
            binary,
            profile: profile.clone(),
            cwd: session_cwd,
            resume_remote_id,
            initial_model,
            initial_config: merged_config,
            approval_mode,
            codex_network_access: full_auto || profiles.codex_network_access,
            oneshot_text: false,
            unattended: full_auto,
            extra_env: agent_launch_env(cx, &canonical_cwd, &extra_env),
            restore_cwd,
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
        let Some((chat_id, cleared_usage_limit)) = cx.update_global::<Self, _>(|reg, cx| {
            let s = reg
                .workspaces
                .get_mut(&canonical_cwd)
                .and_then(|rt| rt.session_mut(local_id))?;
            if s.supports_images == Some(false) && attachments.iter().any(|a| a.image.is_some()) {
                s.last_error = Some(String::from(
                    "This agent does not accept image attachments.",
                ));
                return None;
            }
            // Only the wire prompt includes history. Keep the local message and its chips intact.
            let mut wire_attachments = attachments.to_vec();
            let wire_prompt = if s.needs_history_handoff {
                format_history_handoff(
                    s.messages.iter().map(AsRef::as_ref),
                    prompt,
                    &mut wire_attachments,
                )
            } else {
                prompt.to_owned()
            };
            if let Err(err) = reg.hub.send_prompt(local_id, wire_prompt, wire_attachments) {
                s.run_state = AgentRunState::Error;
                s.turn_started_at = None;
                s.last_error = Some(err.to_string());
                return None;
            }
            let cleared_usage_limit = s.usage_limit_continue.take().is_some();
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
            Some((chat_id, cleared_usage_limit))
        }) else {
            Self::notify_workspace_windows(&canonical_cwd, cx);
            return false;
        };
        if cleared_usage_limit {
            Self::reschedule_usage_limit_timer(cx);
        }
        Self::ensure_working_timer_running(cx);
        Self::pin_windows_timeline_to_bottom(&canonical_cwd, &chat_id, cx);
        Self::notify_workspace_windows(&canonical_cwd, cx);
        true
    }

    /// Cancels the active turn on `local_id`, or cancels a waiting usage-limit continue.
    pub(crate) fn cancel_turn(
        cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) -> Result<(), creso_agents::AgentError> {
        if !cx.has_global::<Self>() {
            return Ok(());
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        if Self::cancel_usage_limit_continue_if_idle(&canonical_cwd, local_id, cx) {
            return Ok(());
        }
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
            if !reg.answer_archive_permission(local_id, &request_id)
                && let Some(rt) = reg.workspaces.get_mut(&canonical_cwd)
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
        if cx
            .global::<Self>()
            .archive_connections
            .contains_key(&local_id)
        {
            return Self::respond_archive_plan(&canonical_cwd, local_id, accepted, reason, cx);
        }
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

        if let Some(provider) = provider {
            let kind = (is_model, is_thought);
            Self::remember_provider_preference(
                &session_cwd,
                provider,
                kind,
                &option_id,
                &value,
                cx,
            );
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

    /// Persists a model (`kind.0`) or thinking level (`kind.1`) choice as the workspace's
    /// preferred value for `provider`, so future new chats there inherit it.
    pub(super) fn remember_provider_preference(
        session_cwd: &Path,
        provider: ProviderId,
        (is_model, is_thought): (bool, bool),
        option_id: &str,
        value: &str,
        cx: &mut App,
    ) {
        if !(is_model || is_thought) || !cx.has_global::<SharedAgentProfiles>() {
            return;
        }
        let mut updated_cfg = cx.global::<SharedAgentProfiles>().config.clone();
        if is_model {
            updated_cfg.set_preferred_model_for_workspace(session_cwd, provider, value.to_owned());
        } else {
            updated_cfg.set_preferred_config_for_workspace(
                session_cwd,
                provider,
                option_id.to_owned(),
                value.to_owned(),
            );
        }
        cx.update_global::<SharedAgentProfiles, _>(|shared, _| {
            shared.persist(updated_cfg);
        });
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
            if !ephemeral
                && rt.load_state == super::StoreLoadState::Loaded
                && rt.chat_store.load_error().is_none()
                && (has_messages || already_stored)
            {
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
        Self::archive_sessions(cwd, &[local_id], cx).pop()
    }

    /// Archives several chats: stores every one with messages, persists the store once, and
    /// closes their sessions. Rewinding chats are skipped; nothing happens until the store has
    /// loaded. Returns the titles of the chats that went into the archive.
    pub(crate) fn archive_sessions(
        cwd: &Path,
        local_ids: &[LocalSessionId],
        cx: &mut App,
    ) -> Vec<String> {
        if !cx.has_global::<Self>() || local_ids.is_empty() {
            return Vec::new();
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        for &local_id in local_ids {
            // Clear any waiting continue first so non-Pilot turn watchers fire on close.
            Self::clear_usage_limit_continue(&canonical_cwd, local_id, cx);
            let closed = Some(String::from("The chat was closed."));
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
            for &local_id in &archivable {
                let Some(stored) = rt.session(local_id).map(|s| s.to_stored_chat(true)) else {
                    continue;
                };
                if !stored.messages.is_empty() {
                    titles.push(stored.title.clone());
                    rt.chat_store.upsert(stored);
                }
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
        Self::reschedule_usage_limit_timer(cx);
        Self::evict_if_unused(&canonical_cwd, cx);
        Self::notify_workspace_windows(&canonical_cwd, cx);
        archived_titles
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
