//! Unified domain commands executed against the global [`AgentRegistry`].
//!
//! Both desktop `CresoWorkspace` views and headless Remote Companion handlers call into these
//! methods so chat creation, prompting, approvals, model/option changes, and archiving behave
//! identically with or without an open window. Subprocess parking lives in `parking.rs`.

use crate::words::ChatError;
use std::path::Path;
use std::sync::Arc;

use crate::context::{Cx, ReadCx};
use crate::tools::Tools;
use creso_agents::{
    ApprovalMode, ChatProfile, LocalSessionId, PlanDecision, ProviderId, SessionLaunchSpec,
    clamp_chat_title,
};
use creso_chats_client::protocol::StartTarget;
use creso_chats_client::target::TargetInfo;
use tracing::info;

use super::AgentRegistry;
use super::chat_start::{ChatStart, start_config};
use super::cli_cache::SharedCliState;
use super::reconnect::missing_profile_notice;
use super::runtime::normalize_workspace_path;
use crate::agent_panel::AgentSessionState;
use crate::agent_panel::state::alone::Asks;
use crate::model_catalog::ModelCatalog;

mod edits;
mod handoff_files;
mod sending;
mod turn_control;

pub(super) use creso_agents::PLAN_CONTINUE_PROMPT;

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
    api_key_choice: Option<bool>,
    session_cwd: std::path::PathBuf,
    restore_cwd: Option<creso_agents::CwdRestore>,
    resume_remote_id: Option<String>,
    initial_model: Option<String>,
    initial_config: std::collections::BTreeMap<String, String>,
    has_run_config: bool,
    full_auto: bool,
    approval_mode: ApprovalMode,
    extra_env: Vec<(String, String)>,
    targeted: bool,
}

pub(super) fn failed_to_start(provider: ProviderId, err: &impl std::fmt::Display) -> ChatError {
    ChatError::StartFailed {
        provider,
        reason: err.to_string(),
    }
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
        cx: &mut Cx<'_>,
    ) -> Result<CreatedChat, ChatError> {
        let Some(profiles) = cx.profiles().cloned().filter(|_| cx.has_global::<Self>()) else {
            return Err(ChatError::RegistryUnavailable);
        };
        SharedCliState::ensure_detected(cx);
        if !profiles.is_provider_enabled(provider) {
            return Err(ChatError::ProviderDisabled(provider));
        }
        let Some(binary) = SharedCliState::resolve_binary(provider, &profiles, cx) else {
            return Err(ChatError::CliNotFound(provider));
        };

        let canonical_cwd = Self::startable_path(cwd, cx)?;
        let profile = profile_id
            .and_then(|id| profiles.profile_by_id(id))
            .or_else(|| profiles.active_profile(provider))
            .cloned();
        let mut spec = SessionLaunchSpec::interactive(
            provider,
            binary,
            profile.clone(),
            canonical_cwd.clone(),
            start.model,
            &profiles,
        );
        spec.prompt_suggestions = Self::asks_for_suggestions(provider, cx);
        let initial_model = spec.initial_model.clone();
        if let Some(thinking) = &start.thinking {
            let known = ModelCatalog::thought_options(provider, initial_model.as_deref(), cx);
            spec.initial_config = start_config(spec.initial_config, Some(thinking), &known);
        }
        if let Some(target) = &start.target {
            spec.cwd = target.info.location()?.to_path_buf();
        } else if let Some(folder) = &start.own.folder {
            spec.cwd.clone_from(folder);
        }
        if let Some(approval) = start.own.approval {
            spec.approval_mode = approval;
        }
        let run_cwd = start.own.folder.clone();
        let run_cwd = run_cwd.unwrap_or_else(|| canonical_cwd.clone());
        spec.extra_env = cx.launch_environment(&canonical_cwd, &start.environment.0);
        let (chat_id, target) = Self::resolve_chat_id(&canonical_cwd, provider, start.target, cx);
        let mcp = if target.is_none() && start.own.delegates == Some(true) {
            crate::editors::attach_with(&mut spec, &canonical_cwd, &run_cwd, &chat_id, true, cx)
        } else {
            Self::attach_session_mcp(&mut spec, &canonical_cwd, &chat_id, target.is_some(), cx)
        };

        let now = cx.now();
        let launched_suggestions = spec.prompt_suggestions;
        let created = cx.update_global::<Self, Result<CreatedChat, ChatError>>(|reg, cx| {
            let local_id = reg
                .hub
                .spawn_session(spec)
                .map_err(|err| failed_to_start(provider, &err))?;
            let title = reuse_title.unwrap_or_else(|| reg.next_chat_title(&canonical_cwd, cx));
            let runtime = reg.ensure_workspace_mut(&canonical_cwd, false);
            let mut state = AgentSessionState::new(
                local_id,
                chat_id.clone(),
                run_cwd,
                provider,
                profile.as_ref(),
                initial_model,
                title,
            );
            state.prompt_suggestions.launched_enabled = launched_suggestions;
            state.start_alone(start.own, start.environment.0);
            if let Some(prompt) = initial_prompt.map(str::trim).filter(|s| !s.is_empty()) {
                state.prompt_queue.enqueue(prompt.to_owned(), Vec::new());
            }
            state.turn_started_at = Some(now);
            if let Some(target) = target {
                state.target = Some(target);
            }
            state.set_mcp(mcp);
            runtime.sessions.push(state);
            reg.session_index.insert(local_id, canonical_cwd.clone());
            Ok(CreatedChat {
                local_id,
                chat_id: chat_id.clone(),
            })
        });
        if created.is_err() {
            Tools::revoke_chat(&canonical_cwd, &chat_id, cx);
        }
        let created = created?;

        info!(
            local_id = created.local_id,
            provider = %provider,
            cwd = %canonical_cwd.display(),
            "Spawned agent session in registry"
        );
        Ok(created)
    }

    fn resolve_chat_id(
        canonical_cwd: &Path,
        provider: ProviderId,
        target: Option<StartTarget>,
        cx: &mut Cx<'_>,
    ) -> (String, Option<TargetInfo>) {
        if let Some(target) = target {
            return (target.chat_id, Some(target.info));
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
        cx: &ReadCx<'_>,
    ) -> Option<DormantConnectInfo> {
        let s = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)?
            .session(local_id)?;
        if s.hub_connected || !profiles.is_provider_enabled(s.provider) {
            return None;
        }
        let (session_cwd, restore_cwd) = match s.target_folder() {
            Some(folder) => (folder.ok()?.to_path_buf(), None),
            None => (
                s.cwd.clone(),
                crate::editors::restore_cwd(canonical_cwd, &s.cwd, &s.title, cx),
            ),
        };
        let (initial_config, has_run_config) = s.run_config.as_ref().map_or_else(
            || (s.thought_config_overrides(), false),
            |config| (config.clone(), true),
        );
        Some(DormantConnectInfo {
            chat_id: s.chat_id.clone(),
            provider: s.provider,
            profile_id: s.profile_id.clone(),
            api_key_choice: s.api_key_choice,
            session_cwd,
            restore_cwd,
            resume_remote_id: s.remote_session_id.clone(),
            initial_model: s.selected_model.clone(),
            initial_config,
            has_run_config,
            full_auto: s.full_auto,
            approval_mode: s.approval_mode(canonical_cwd, profiles),
            extra_env: s.run_env.clone(),
            targeted: s.target.is_some(),
        })
    }

    fn attach_session_mcp(
        spec: &mut SessionLaunchSpec,
        canonical_cwd: &Path,
        chat_id: &str,
        targeted: bool,
        cx: &Cx<'_>,
    ) -> creso_chats_client::mcp::SessionMcp {
        if targeted {
            return creso_chats_client::mcp::SessionMcp::default();
        }
        let run_cwd = spec.cwd.clone();
        crate::editors::attach(spec, canonical_cwd, &run_cwd, chat_id, cx)
    }

    /// Connects a dormant session to its CLI and returns the live session ID.
    pub fn ensure_session_connected(
        cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut Cx<'_>,
    ) -> LocalSessionId {
        if !cx.has_global::<Self>() {
            return local_id;
        }
        Self::park_idle_subprocesses(Some(local_id), cx);
        SharedCliState::ensure_detected(cx);

        let canonical_cwd = normalize_workspace_path(cwd);
        Self::close_if_restart_due(&canonical_cwd, local_id, cx);
        let Some(profiles) = cx.profiles().cloned() else {
            return local_id;
        };
        Self::leave_vanished_server_profile(&canonical_cwd, local_id, &profiles, cx);
        let Some(info) = Self::dormant_connect_info(&canonical_cwd, local_id, &profiles, cx) else {
            return local_id;
        };
        let DormantConnectInfo {
            chat_id,
            provider,
            profile_id,
            api_key_choice,
            session_cwd,
            restore_cwd,
            resume_remote_id,
            initial_model,
            initial_config,
            has_run_config,
            full_auto,
            approval_mode,
            extra_env,
            targeted,
        } = info;

        let Some(binary) = SharedCliState::resolve_binary(provider, &profiles, cx) else {
            Self::record_connect_error(
                &canonical_cwd,
                local_id,
                ChatError::CliNotFound(provider),
                cx,
            );
            return local_id;
        };

        // Another account would start a different conversation; let the user pick one.
        let ChatProfile::Use(profile) =
            profiles.resolve_chat_profile(provider, profile_id.as_deref())
        else {
            let notice = missing_profile_notice(&profiles, provider, profile_id.as_deref());
            Self::record_connect_error(&canonical_cwd, local_id, notice, cx);
            return local_id;
        };
        // The chat's own "Use API key" choice reaches the CLI through its launch environment.
        let profile = profile.map(|profile| profile.with_api_key_choice(api_key_choice));
        let merged_config = if has_run_config || !initial_config.is_empty() {
            initial_config
        } else {
            profiles.preferred_config_for_workspace(&session_cwd, provider)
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
            access: creso_agents::SessionAccess::for_chat(full_auto),
            extra_env: cx.launch_environment(&canonical_cwd, &extra_env),
            restore_cwd,
            mcp_servers: Vec::new(),
            system_instructions: None,
            prompt_suggestions: !full_auto && Self::asks_for_suggestions(provider, cx),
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

    /// Accepts or rejects whichever plan `local_id` waits for now, if any: for a program that
    /// decides by itself. An answer of the user names its plan ([`Self::respond_plan`]).
    ///
    /// # Errors
    /// Returns an error if the plan response cannot be delivered to the agent.
    pub fn answer_open_plan(
        cwd: &Path,
        local_id: LocalSessionId,
        accepted: bool,
        cx: &mut Cx<'_>,
    ) -> Result<(), ChatError> {
        let request_id = cx
            .try_global::<Self>()
            .and_then(|reg| reg.workspace(&normalize_workspace_path(cwd)))
            .and_then(|rt| rt.session(local_id)?.open_plan())
            .map(ToOwned::to_owned);
        request_id.map_or(Ok(()), |request_id| {
            Self::respond_plan(cwd, local_id, &request_id, accepted, None, cx)
        })
    }

    /// Accepts or rejects plan `request_id` (`cursor/create_plan`).
    ///
    /// # Errors
    /// [`ChatError::AlreadyAnswered`] when the chat does not wait for this plan any more;
    /// otherwise an error if the plan response cannot be delivered to the agent.
    pub fn respond_plan(
        cwd: &Path,
        local_id: LocalSessionId,
        request_id: &str,
        accepted: bool,
        reason: Option<String>,
        cx: &mut Cx<'_>,
    ) -> Result<(), ChatError> {
        if !cx.has_global::<Self>() {
            return Err(ChatError::RegistryUnavailable);
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        if cx
            .global::<Self>()
            .archive_connections
            .contains_key(&local_id)
        {
            return Self::respond_archive_plan(local_id, request_id, accepted, reason, cx);
        }
        let open = cx
            .global::<Self>()
            .workspaces
            .get(&canonical_cwd)
            .and_then(|rt| rt.session(local_id)?.open_plan());
        if open != Some(request_id) {
            return Err(ChatError::AlreadyAnswered);
        }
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
                .is_some_and(|s| s.finish_plan_review(request_id, decision, cx.now()));
            let send_res = reg
                .hub
                .respond_plan(local_id, request_id.to_owned(), accepted, reason);
            if accepted {
                let has_mode = reg
                    .workspaces
                    .get(&canonical_cwd)
                    .and_then(|rt| rt.session(local_id))
                    .is_some_and(|s| s.config_options.iter().any(|opt| opt.id == "mode"));
                if has_mode {
                    if let Some(rt) = reg.workspaces.get_mut(&canonical_cwd)
                        && let Some(s) = rt.session_mut(local_id)
                        && let Some(opt) = Arc::make_mut(&mut s.config_options)
                            .iter_mut()
                            .find(|opt| opt.id == "mode")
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
        send_res.map_err(ChatError::from)
    }

    /// Sends the synthetic Cursor plan execution prompt if the planning turn already ended.
    pub(super) fn dispatch_plan_continue_if_needed(
        cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut Cx<'_>,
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
        Self::with_session_mut(&canonical_cwd, local_id, cx, |s| {
            s.next_asks = Asks::AsBefore;
        });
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
        cx: &mut Cx<'_>,
    ) -> Result<(), creso_agents::AgentError> {
        Self::set_option(cwd, local_id, (option_id, value), false, cx)
    }

    /// Like [`Self::set_config_option`]. With `only_chat` new chats do not start with it.
    ///
    /// # Errors
    /// Returns an error if the agent hub cannot deliver the option change.
    pub fn set_option(
        cwd: &Path,
        local_id: LocalSessionId,
        (option_id, value): (String, String),
        only_chat: bool,
        cx: &mut Cx<'_>,
    ) -> Result<(), creso_agents::AgentError> {
        if !cx.has_global::<Self>() {
            return Ok(());
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        let (is_model, is_thought, provider, session_cwd, selected_model, profile_id) = cx
            .update_global::<Self, _>(|reg, _| {
                let mut is_model = option_id == "model";
                let mut is_thought = false;
                let mut provider = None;
                let mut session_cwd = canonical_cwd.clone();
                let mut selected_model = None;
                let mut profile_id = None;
                if let Some(rt) = reg.workspaces.get_mut(&canonical_cwd)
                    && let Some(s) = rt.session_mut(local_id)
                {
                    provider = Some(s.provider);
                    profile_id.clone_from(&s.profile_id);
                    session_cwd.clone_from(&s.cwd);
                    if let Some(opt) = Arc::make_mut(&mut s.config_options)
                        .iter_mut()
                        .find(|opt| opt.id == option_id)
                    {
                        opt.current_value.clone_from(&value);
                        is_model = opt.is_model_option();
                        is_thought = opt.is_thought_option();
                    }
                    if is_model {
                        s.selected_model = Some(value.clone());
                    }
                    selected_model.clone_from(&s.selected_model);
                }
                (
                    is_model,
                    is_thought,
                    provider,
                    session_cwd,
                    selected_model,
                    profile_id,
                )
            });

        if let Some(provider) = provider.filter(|_| !only_chat) {
            let is_thought = is_thought
                || (!is_model
                    && ModelCatalog::thought_options(provider, selected_model.as_deref(), cx)
                        .iter()
                        .any(|opt| opt.id == option_id));
            let kind = (is_model, is_thought);
            Self::remember_provider_preference(
                &session_cwd,
                (provider, profile_id.as_deref()),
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
        // Some agents learn the model's context size and what their background tasks run on only
        // when they start: the next message starts them again for the picked model. Stopping the
        // agent right here would fail the change it is still applying.
        if is_model
            && provider.is_some_and(|provider| {
                cx.profiles()
                    .is_some_and(|p| p.model_change_needs_restart(provider, profile_id.as_deref()))
            })
        {
            Self::with_session_mut(&canonical_cwd, local_id, cx, |s| {
                s.restart_for_model(selected_model);
            });
        }
        res
    }

    /// Renames a chat and saves it.
    pub fn rename_chat(
        cwd: &Path,
        local_id: LocalSessionId,
        raw_title: &str,
        cx: &mut Cx<'_>,
    ) -> bool {
        if !cx.has_global::<Self>() {
            return false;
        }
        let title = clamp_chat_title(raw_title);
        if title.is_empty() {
            return false;
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        cx.update_global::<Self, _>(|reg, cx| {
            let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) else {
                return false;
            };
            let Some(s) = rt.session_mut(local_id) else {
                return false;
            };
            s.title.clone_from(&title);
            s.title_locked = true;
            reg.persist_live_session_inner(&canonical_cwd, local_id, cx);
            true
        })
    }
}
