//! Unified domain commands executed against the global [`AgentRegistry`].
//!
//! Both desktop `CresoWorkspace` views and headless Remote Companion handlers call into these
//! methods so chat creation, prompting, approvals, model/option changes, and archiving behave
//! identically with or without an open window. Subprocess parking lives in `parking.rs`.

use std::path::Path;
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
use crate::host::agent_launch_env;
use crate::model_catalog::ModelCatalog;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

/// Synthetic follow-up after the user accepts a Cursor plan.
pub(super) const PLAN_CONTINUE_PROMPT: &str = "The plan was approved. Continue executing it now toward completing the user's original request.";

/// Outcome returned when spawning a new chat session.
#[derive(Debug)]
pub struct CreatedChat {
    pub local_id: LocalSessionId,
    pub chat_id: String,
}

struct DormantConnectInfo {
    chat_id: String,
    provider: ProviderId,
    profile_id: Option<String>,
    session_cwd: std::path::PathBuf,
    restore_cwd: Option<creso_agents::CwdRestore>,
    resume_remote_id: Option<String>,
    initial_model: Option<String>,
    initial_config: std::collections::BTreeMap<String, String>,
    full_auto: bool,
    extra_env: Vec<(String, String)>,
    targeted: bool,
}

impl AgentRegistry {
    /// Creates a chat in `cwd` with the requested model, effort, title, and optional first prompt.
    ///
    /// # Errors
    /// Returns an error if the registry, provider, or requested target is unavailable or the CLI fails to start.
    pub fn create_chat(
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
        SharedCliState::ensure_detected(cx);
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
        let mut spec = SessionLaunchSpec {
            provider,
            binary,
            profile: profile.clone(),
            cwd: match &start.target {
                Some((_, t)) => t.location()?.to_path_buf(),
                None => canonical_cwd.clone(),
            },
            resume_remote_id: None,
            initial_model: initial_model.clone(),
            initial_config,
            approval_mode,
            codex_network_access: profiles.codex_network_access,
            oneshot_text: false,
            unattended: false,
            extra_env: agent_launch_env(cx, &canonical_cwd, &[]),
            restore_cwd: None,
            mcp_servers: Vec::new(),
        };
        let (chat_id, target) = Self::resolve_chat_id(&canonical_cwd, provider, start.target, cx);
        let mcp =
            Self::attach_session_mcp(&mut spec, &canonical_cwd, &chat_id, target.is_some(), cx);

        let created = cx.update_global::<Self, Result<CreatedChat, String>>(|reg, _| {
            let local_id = reg
                .hub
                .spawn_session(spec)
                .map_err(|err| format!("Failed to start {}: {err}", provider.display_name()))?;
            let runtime = reg.ensure_workspace_mut(&canonical_cwd, false);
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
            state.target = target;
            state.set_mcp(mcp);
            runtime.sessions.push(state);
            reg.session_index.insert(local_id, canonical_cwd.clone());
            Ok(CreatedChat {
                local_id,
                chat_id: chat_id.clone(),
            })
        });
        if created.is_err() {
            crate::host::revoke_chat(&canonical_cwd, &chat_id, cx);
        }
        let created = created?;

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

    fn resolve_chat_id(
        canonical_cwd: &Path,
        provider: ProviderId,
        target: Option<(String, super::targets::Target)>,
        cx: &mut App,
    ) -> (String, Option<super::targets::Target>) {
        if let Some((id, target)) = target {
            return (id, Some(target));
        }
        let id = cx.update_global::<Self, _>(|reg, _| {
            reg.ensure_workspace_mut(canonical_cwd, false)
                .alloc_chat_id(provider)
        });
        (id, None)
    }

    fn dormant_connect_info(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        profiles: &creso_agents::AgentProfilesConfig,
        cx: &App,
    ) -> Option<DormantConnectInfo> {
        let s = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)?
            .session(local_id)?;
        if s.hub_connected || !profiles.is_provider_enabled(s.provider) {
            return None;
        }
        let (session_cwd, restore_cwd) = match &s.target {
            Some(t) => (t.location().ok()?.to_path_buf(), None),
            None => (
                s.cwd.clone(),
                crate::host::chat_cwd_restore(canonical_cwd, &s.cwd, &s.title, cx),
            ),
        };
        Some(DormantConnectInfo {
            chat_id: s.chat_id.clone(),
            provider: s.provider,
            profile_id: s.profile_id.clone(),
            session_cwd,
            restore_cwd,
            resume_remote_id: s.remote_session_id.clone(),
            initial_model: s.selected_model.clone(),
            initial_config: s.thought_config_overrides(),
            full_auto: s.full_auto,
            extra_env: s.run_env.clone(),
            targeted: s.target.is_some(),
        })
    }

    fn attach_session_mcp(
        spec: &mut SessionLaunchSpec,
        canonical_cwd: &Path,
        chat_id: &str,
        targeted: bool,
        cx: &App,
    ) -> crate::host::SessionMcp {
        if targeted {
            return crate::host::SessionMcp::default();
        }
        let run_cwd = spec.cwd.clone();
        crate::host::attach(spec, canonical_cwd, &run_cwd, chat_id, cx)
    }

    /// Connects a dormant session to its CLI and returns the live session ID.
    pub fn ensure_session_connected(
        cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) -> LocalSessionId {
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return local_id;
        }
        Self::park_idle_subprocesses(Some(local_id), cx);
        SharedCliState::ensure_detected(cx);

        let canonical_cwd = normalize_workspace_path(cwd);
        let profiles = cx.global::<SharedAgentProfiles>().config.clone();
        let Some(info) = Self::dormant_connect_info(&canonical_cwd, local_id, &profiles, cx) else {
            return local_id;
        };
        let DormantConnectInfo {
            chat_id,
            provider,
            profile_id,
            session_cwd,
            restore_cwd,
            resume_remote_id,
            initial_model,
            initial_config,
            full_auto,
            extra_env,
            targeted,
        } = info;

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
            // Pilot and routines can run in a worktree of the chat's owning workspace.
            profiles.approval_mode_for_workspace(&canonical_cwd)
        };
        let mut spec = SessionLaunchSpec {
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
            mcp_servers: Vec::new(),
        };
        let mcp = Self::attach_session_mcp(&mut spec, &canonical_cwd, &chat_id, targeted, cx);

        Self::spawn_reconnected_session(
            &canonical_cwd,
            local_id,
            provider,
            profile.as_ref(),
            (spec, mcp),
            cx,
        )
    }

    /// Dispatches a prompt immediately on a connected live session.
    pub fn dispatch_prompt_now(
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
            if let Some(t) = &s.target
                && let Err(error) = t.location()
            {
                s.last_error = Some(error);
                return None;
            }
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
            if let Some(target) = &s.target {
                target.map_attachments(&canonical_cwd, &mut wire_attachments);
            }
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
    ///
    /// # Errors
    /// Returns an error if the agent hub cannot deliver the cancellation.
    pub fn cancel_turn(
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
    ///
    /// # Errors
    /// Returns an error if the agent hub cannot deliver the response.
    pub fn respond_permission(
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
    ///
    /// # Errors
    /// Returns an error if the plan response cannot be delivered to the agent.
    pub fn respond_plan(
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

    /// Applies a runtime configuration option and remembers workspace defaults.
    ///
    /// # Errors
    /// Returns an error if the agent hub cannot deliver the option change.
    pub fn set_config_option(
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
        let (is_model, is_thought, provider, session_cwd, selected_model) = cx
            .update_global::<Self, _>(|reg, _| {
                let mut is_model = option_id == "model";
                let mut is_thought = false;
                let mut provider = None;
                let mut session_cwd = canonical_cwd.clone();
                let mut selected_model = None;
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
                    selected_model.clone_from(&s.selected_model);
                }
                (is_model, is_thought, provider, session_cwd, selected_model)
            });

        if let Some(provider) = provider {
            let is_thought = is_thought
                || (!is_model
                    && ModelCatalog::thought_options(provider, selected_model.as_deref(), cx)
                        .iter()
                        .any(|opt| opt.id == option_id));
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
    pub fn rename_chat(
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
}
