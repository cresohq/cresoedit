//! Delegated runs: a chat's agent hands a subtask to another allowed agent.
//!
//! The call arrives through CresoEdit's MCP server. The subagent runs as a hidden session in the same project folder with the chat's
//! approval mode and no MCP servers (so it cannot delegate again). Its tool calls show inside a
//! subagent block in the delegating chat, its permission prompts appear there labeled with the
//! agent, and its final answer goes back to the waiting tool call.
//!
//! Unused means free: no global exists and nothing runs until the first delegation call.

mod control;
mod fallback;
pub mod guidance;
mod history;
pub mod knowledge;
pub mod model;
mod routing;

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::time::Instant;

use creso_agents::creso_mcp::delegation::{
    DelegateRequest, DelegationOutcome, DelegationRequest, DelegationStatus, ResolvedTarget,
    SelectError, SelectionContext, resolve_targets, select_target, subagent_prompt,
};
use creso_agents::{ApprovalMode, LocalSessionId, SessionLaunchSpec};
use creso_core::agent_delegation::AgentDelegationSettings;
use gpui_kit::{App, BorrowAppContext, Global};
use tracing::info;

use self::fallback::AfterFailure;
pub use self::model::SessionDelegation;
use self::model::{ChildLink, DelegationBook, RunEntry, RunFallback};
pub use self::routing::ChildChange;
use super::AgentRegistry;
use super::cli_cache::SharedCliState;
use super::runtime::normalize_workspace_path;
use crate::agent_panel::AgentSessionState;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

/// Delegated runs going on; created on the first delegation call.
#[derive(Debug, Default)]
pub struct Delegations {
    book: DelegationBook,
    timers: BTreeMap<u64, gpui_kit::Task<()>>,
    waits: BTreeMap<u64, gpui_kit::Task<()>>,
}

impl Global for Delegations {}

/// One `delegate_task` call from a chat's agent.
#[derive(Debug)]
pub struct DelegationCall {
    /// Project the calling chat belongs to.
    pub project: PathBuf,
    /// Calling chat.
    pub chat_id: String,
    /// The checked call arguments.
    pub request: DelegationRequest,
    /// Current delegation settings.
    pub settings: AgentDelegationSettings,
    /// Receives the result once the run ends.
    pub reply: std::sync::mpsc::SyncSender<Result<Value, String>>,
}

/// What a new run needs from the delegating chat.
struct ParentInfo {
    provider: creso_agents::ProviderId,
    cwd: PathBuf,
    full_auto: bool,
    run_env: Vec<(String, String)>,
}

/// What `event` may change in a delegating chat, checked only while delegated runs exist.
pub(super) fn child_change(event: &creso_agents::AgentEvent, cx: &App) -> Option<ChildChange> {
    if cx
        .try_global::<Delegations>()
        .is_none_or(|d| d.book.running() == 0)
    {
        return None;
    }
    match event {
        creso_agents::AgentEvent::ToolCallUpdated { tool_call, .. } => {
            Some(ChildChange::ToolCall(tool_call.call_id.clone()))
        }
        creso_agents::AgentEvent::PermissionRequested { .. } => Some(ChildChange::Permission),
        _ => None,
    }
}

impl AgentRegistry {
    /// The targets a chat could delegate to right now.
    #[must_use]
    pub fn delegation_targets(settings: &AgentDelegationSettings, cx: &App) -> Vec<ResolvedTarget> {
        cx.try_global::<SharedAgentProfiles>()
            .map_or_default(|profiles| resolve_targets(settings, &profiles.config))
    }

    /// Whether the user turned delegation on for chat `chat_id` of `project`.
    #[must_use]
    pub fn chat_delegation_enabled(project: &Path, chat_id: &str, cx: &App) -> bool {
        cx.try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(&normalize_workspace_path(project)))
            .and_then(|runtime| runtime.session_by_chat_id(chat_id))
            .is_some_and(|session| session.delegation.enabled)
    }

    /// The provider of chat `chat_id` of `project`, when it is open.
    #[must_use]
    pub fn chat_provider(
        project: &Path,
        chat_id: &str,
        cx: &App,
    ) -> Option<creso_agents::ProviderId> {
        cx.try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(&normalize_workspace_path(project)))
            .and_then(|runtime| runtime.session_by_chat_id(chat_id))
            .map(|session| session.provider)
    }

    /// Turns delegation on or off for one chat. An idle connected chat is parked so its next
    /// message reconnects with (or without) the delegation tools.
    pub fn set_chat_delegation(cwd: &Path, local_id: LocalSessionId, enabled: bool, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical = normalize_workspace_path(cwd);
        cx.update_global::<Self, _>(|reg, cx| {
            let Some(session) = reg
                .workspaces
                .get_mut(&canonical)
                .and_then(|rt| rt.session_mut(local_id))
                .filter(|session| !session.ephemeral && session.delegation.enabled != enabled)
            else {
                return;
            };
            session.delegation.enabled = enabled;
            if !enabled {
                session.delegation.guidance_sent = false;
            }
            reg.persist_live_session_inner(&canonical, local_id, cx);
        });
        Self::notify_workspace_windows(&canonical, cx);
    }

    /// Before chat session `local_id` gets a prompt: closes its CLI when it started with other
    /// delegation tools or for another model than the chat now wants, so connecting it again
    /// brings the right ones.
    /// Only an idle chat that loses nothing by reconnecting is closed.
    pub(in crate::agent_registry) fn close_if_restart_due(
        canonical: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) {
        let active = crate::host::config(cx).is_some_and(|c| c.agent_delegation.is_active());
        let chat_id = cx.update_global::<Self, _>(|reg, _| {
            let runtime = reg.workspaces.get(canonical)?;
            let chat_id = runtime
                .session(local_id)
                .filter(|session| {
                    model::delegation_restart_due(session, active)
                        || (session.model_restart_due && session.can_restart_before_prompt())
                })?
                .chat_id
                .clone();
            reg.close_hub_session(local_id);
            let session = reg.workspaces.get_mut(canonical)?.session_mut(local_id)?;
            session.mark_parked();
            info!(local_id, "Restarting agent before the next prompt");
            Some(chat_id)
        });
        if let Some(chat_id) = chat_id {
            crate::host::revoke_chat(canonical, &chat_id, cx);
        }
    }

    /// Starts a delegated run for `call`; its reply channel gets the result when the run ends,
    /// or at once when the call is refused.
    pub fn start_delegation(call: DelegationCall, cx: &mut App) {
        let reply = call.reply.clone();
        if let Err(outcome) = Self::try_start_delegation(call, cx) {
            let _ = reply.try_send(Ok(outcome.to_json()));
        }
    }

    fn try_start_delegation(
        call: DelegationCall,
        cx: &mut App,
    ) -> Result<(), Box<DelegationOutcome>> {
        let DelegationCall {
            project,
            chat_id,
            request,
            settings,
            reply,
        } = call;
        if !settings.is_active() {
            return Err(Box::new(DelegationOutcome::rejected(
                "Delegation is turned off in Settings → Delegation.",
            )));
        }
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return Err(Box::new(DelegationOutcome::rejected(
                "Agent registry unavailable.",
            )));
        }
        let canonical = normalize_workspace_path(&project);
        let parent = Self::delegating_parent(&canonical, &chat_id, cx)?;
        let request = match request {
            DelegationRequest::Start(request) => request,
            control => {
                Self::control_delegation(&canonical, &chat_id, control, &settings, reply, cx)
                    .map_err(|error| Box::new(DelegationOutcome::rejected(error)))?;
                return Ok(());
            }
        };
        let running = cx
            .try_global::<Delegations>()
            .map_or(0, |d| d.book.running());
        let can_start = cx
            .try_global::<Delegations>()
            .is_none_or(|d| d.book.can_start(settings.max_parallel));
        if !can_start {
            return Err(Box::new(DelegationOutcome::rejected(format!(
                "{running} delegated subagents are already running (limit {}). Wait for one to finish.",
                settings.max_parallel
            ))));
        }
        let targets = Self::delegation_targets(&settings, cx);
        let problems = Self::target_problems(cx);
        let known = |target: &ResolvedTarget| problems.of(target);
        let context = SelectionContext {
            chat_provider: Some(parent.provider),
            settings: &settings,
            problem: &known,
            tried: &[],
        };
        let (target, note) = match select_target(&targets, &request, &context) {
            Ok(selection) => (selection.target.clone(), selection.note),
            Err(SelectError::Rejected(error)) => {
                return Err(Box::new(DelegationOutcome::rejected(error)));
            }
            Err(SelectError::Skipped(reason)) => {
                Self::show_skipped_launch(&canonical, &chat_id, &request, &reason, cx);
                return Err(Box::new(DelegationOutcome::skipped(reason)));
            }
        };
        let fallback = RunFallback {
            request: Some(request.clone()),
            tried: vec![target.id.clone()],
            note,
            retryable: true,
        };
        let spec = Self::delegation_spec(&canonical, &parent, &target, &request, cx)?;
        let agent = target.label();
        let timeout = Duration::from_secs(settings.timeout_secs());
        let run_id = cx.default_global::<Delegations>().book.next_run_id();
        let (child, launch_call_id) = Self::spawn_delegated_session(
            &canonical, &chat_id, run_id, spec, &target, &request, parent, None, cx,
        )
        .map_err(|error| Box::new(DelegationOutcome::failed(&target, error)))?;
        info!(run_id, child, agent = %agent, "Started delegated subagent");
        Self::record_run(
            RunEntry {
                run_id,
                child,
                project: canonical,
                parent_chat_id: chat_id,
                launch_call_id,
                target,
                started: Instant::now(),
                reply: None,
                read_only: request.read_only,
                role: request.role,
                background: request.background,
                first_message: 0,
                initial_tokens: 0,
                initial_cost: 0.0,
                fallback,
            },
            timeout,
            reply,
            cx,
        );
        Ok(())
    }

    fn delegation_spec(
        canonical: &Path,
        parent: &ParentInfo,
        target: &ResolvedTarget,
        request: &DelegateRequest,
        cx: &App,
    ) -> Result<SessionLaunchSpec, Box<DelegationOutcome>> {
        let profiles = cx.global::<SharedAgentProfiles>().config.clone();
        let Some(binary) = SharedCliState::resolve_binary(target.provider, &profiles, cx) else {
            return Err(Box::new(DelegationOutcome::failed(
                target,
                format!(
                    "{} CLI is not installed — install it in Settings → Providers.",
                    target.provider.display_name()
                ),
            )));
        };
        // The subagent never gets broader rights than the chat that delegated to it.
        let approval_mode = if request.read_only {
            ApprovalMode::Ask
        } else if parent.full_auto {
            ApprovalMode::AutoApprove
        } else {
            profiles.approval_mode_for_workspace(canonical)
        };
        let spec = SessionLaunchSpec {
            provider: target.provider,
            binary,
            profile: target.profile.clone(),
            cwd: parent.cwd.clone(),
            resume_remote_id: None,
            initial_model: target.model.clone(),
            initial_config: BTreeMap::new(),
            approval_mode,
            codex_network_access: !request.read_only
                && (parent.full_auto || profiles.codex_network_access),
            oneshot_text: false,
            access: if request.read_only {
                creso_agents::SessionAccess::ReadOnly
            } else {
                creso_agents::SessionAccess::for_chat(parent.full_auto)
            },
            extra_env: crate::host::agent_launch_env(cx, canonical, &parent.run_env),
            restore_cwd: None,
            // No MCP servers: a subagent cannot delegate further.
            mcp_servers: Vec::new(),
            system_instructions: None,
        };
        Ok(spec)
    }

    fn delegating_parent(
        canonical: &Path,
        chat_id: &str,
        cx: &App,
    ) -> Result<ParentInfo, Box<DelegationOutcome>> {
        let session = cx
            .global::<Self>()
            .workspaces
            .get(canonical)
            .and_then(|runtime| runtime.session_by_chat_id(chat_id))
            .ok_or_else(|| {
                Box::new(DelegationOutcome::rejected(
                    "The delegating chat is not open.",
                ))
            })?;
        if !session.delegation.enabled {
            return Err(Box::new(DelegationOutcome::rejected(
                "Delegation is turned off for this chat.",
            )));
        }
        if session.delegation.child.is_some() || session.target.is_some() {
            return Err(Box::new(DelegationOutcome::rejected(
                "This chat cannot delegate subtasks.",
            )));
        }
        Ok(ParentInfo {
            provider: session.provider,
            cwd: session.cwd.clone(),
            full_auto: session.full_auto,
            run_env: session.run_env.clone(),
        })
    }

    /// Starts the hidden session and adds the run's block to the delegating chat (or reuses
    /// block `existing_launch` for a retry). Returns the session id and the block's call id.
    #[expect(
        clippy::too_many_arguments,
        reason = "one call site that passes the parts of a run it just checked"
    )]
    fn spawn_delegated_session(
        canonical: &Path,
        chat_id: &str,
        run_id: u64,
        spec: SessionLaunchSpec,
        target: &ResolvedTarget,
        request: &DelegateRequest,
        parent: ParentInfo,
        existing_launch: Option<&str>,
        cx: &mut App,
    ) -> Result<(LocalSessionId, String), String> {
        let agent = target.label();
        cx.update_global::<Self, _>(|reg, _| {
            let local_id = reg.hub.spawn_session(spec).map_err(|err| {
                format!("Failed to start {}: {err}", target.provider.display_name())
            })?;
            let runtime = reg.ensure_workspace_mut(canonical, false);
            let child_chat_id = runtime.alloc_chat_id(target.provider);
            let info = model::launch_info(&agent, &request.title, &request.task);
            let launch_call_id = match existing_launch {
                Some(existing) => existing.to_owned(),
                None => runtime
                    .sessions
                    .iter_mut()
                    .find(|s| !s.ephemeral && s.chat_id == chat_id)
                    .map_or_else(
                        || format!("{}{run_id}", model::LAUNCH_PREFIX),
                        |session| add_launch(session, run_id, info, &request.task),
                    ),
            };
            let mut state = AgentSessionState::new(
                local_id,
                child_chat_id,
                parent.cwd,
                target.provider,
                target.profile.as_ref(),
                target.model.clone(),
                request.title.clone(),
            );
            state.ephemeral = true;
            state.full_auto = parent.full_auto && !request.read_only;
            state.run_env = parent.run_env;
            state.delegation.child = Some(ChildLink {
                read_only: request.read_only,
                run_id,
                parent_chat_id: chat_id.to_owned(),
                launch_call_id: launch_call_id.clone(),
                agent,
            });
            state
                .prompt_queue
                .enqueue(subagent_prompt(request), Vec::new());
            runtime.sessions.push(state);
            reg.session_index.insert(local_id, canonical.to_path_buf());
            Ok((local_id, launch_call_id))
        })
    }

    /// Ends run `run_id` as timed out after `timeout`.
    fn run_timer(run_id: u64, timeout: Duration, cx: &App) -> gpui_kit::Task<()> {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(timeout).await;
            cx.update(|cx| {
                Self::finish_delegation(
                    run_id,
                    DelegationStatus::TimedOut,
                    Some(format!(
                        "The subagent ran longer than the time limit ({} min) and was stopped.",
                        timeout.as_secs() / 60
                    )),
                    cx,
                );
            });
        })
    }

    fn record_run(mut entry: RunEntry, timeout: Duration, reply: history::Reply, cx: &mut App) {
        let run_id = entry.run_id;
        let timer = Self::run_timer(run_id, timeout, cx);
        let canonical = entry.project.clone();
        cx.update_global::<Self, _>(|reg, _| {
            if let Some(parent) = reg.workspaces.get_mut(&canonical).and_then(|rt| {
                rt.sessions
                    .iter_mut()
                    .find(|s| !s.ephemeral && s.chat_id == entry.parent_chat_id)
            }) {
                parent.delegation.active += 1;
            }
        });
        if entry.background {
            let _ = reply.try_send(Ok(serde_json::json!({"run_id":run_id,"status":"running"})));
        } else {
            entry.reply = Some(reply);
        }
        let d = cx.default_global::<Delegations>();
        d.timers.insert(run_id, timer);
        d.book.insert(entry);
        Self::notify_workspace_windows(&canonical, cx);
        Self::ensure_working_timer_running(cx);
    }

    /// Completes one turn. Only successful sessions remain available for follow-ups.
    pub fn finish_delegation(
        run_id: u64,
        status: DelegationStatus,
        error: Option<String>,
        cx: &mut App,
    ) {
        if !cx.has_global::<Delegations>() {
            return;
        }
        let (status, error) = match Self::after_failure(run_id, status, error, cx) {
            AfterFailure::End(status, error) => (status, error),
            AfterFailure::Retried => return,
        };
        let Some(entry) = cx.update_global::<Delegations, _>(|d, _| d.book.take(run_id)) else {
            return;
        };
        let child = Self::run_session(&entry, cx);
        let retain = child.is_some_and(|s| {
            s.hub_connected && !s.background.keeps_alive(std::time::SystemTime::now())
        });
        let messages = child
            .and_then(|s| s.messages.get(entry.first_message..))
            .unwrap_or_default();
        let result = child.map_or_else(Default::default, |s| model::child_result(messages, &s.cwd));
        let mut outcome = model::outcome(&entry.target, status, result, error);
        outcome.details.run_id = run_id;
        outcome.details.read_only = entry.read_only;
        outcome.details.note.clone_from(&entry.fallback.note);
        outcome.details.tool_calls = Self::run_titles(&entry, cx);
        outcome.details.duration_seconds = entry.started.elapsed().as_secs();
        if let Some(s) = child {
            let tokens = s.usage.total_tokens().saturating_sub(entry.initial_tokens);
            let cost = s.usage.cost.as_ref().map(|cost| serde_json::json!({"amount":(cost.amount-entry.initial_cost).max(0.0),"currency":cost.currency}));
            if tokens > 0 || cost.is_some() {
                outcome.details.usage = Some(serde_json::json!({"tokens":tokens,"cost":cost}));
            }
        }
        info!(run_id, status = status.as_str(), "Delegated subagent ended");
        let project = entry.project.clone();
        let chat = entry.parent_chat_id.clone();
        let child_id = entry.child;
        let parent = cx
            .try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(&project))
            .and_then(|rt| rt.session_by_chat_id(&chat));
        let enabled = parent.is_some_and(|s| s.delegation.enabled)
            && crate::host::config(cx).is_some_and(|c| {
                c.agent_delegation.is_active() && c.agent_delegation.wake_on_finish
            });
        Self::show_delegation_end(&entry, &outcome, cx);
        let wake = cx.update_global::<Delegations, _>(|d, cx| {
            d.timers.remove(&run_id);
            d.book.overlap(&entry, &mut outcome);
            let wake = d
                .book
                .complete(entry, outcome, enabled, &|r| Self::run_titles(r, cx));
            d.waits.retain(|id, _| d.book.waiting(*id));
            wake
        });
        Self::surface_waiting_child_permission(&project, &chat, cx);
        if let Some(wake) = wake {
            Self::queue_wake(&project, &chat, wake, cx);
        }
        if status == DelegationStatus::Completed {
            if retain {
                Self::retain_for_follow_up(run_id, cx);
            } else {
                Self::release_session(run_id, cx);
            }
        } else {
            Self::discard_ephemeral_session(child_id, cx);
        }
        if let Some(local_id) = Self::find_local_id_by_chat_id(&project, &chat, cx) {
            // Defer until any enclosing Stop or automation teardown has settled.
            let cwd = project.clone();
            cx.defer(move |cx| {
                Self::fire_turn_watcher(&cwd, local_id, None, false, cx);
                Self::park_session_if_auto_parkable(local_id, cx);
            });
        }
        Self::notify_workspace_windows(&project, cx);
    }

    fn show_delegation_end(entry: &RunEntry, outcome: &DelegationOutcome, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|reg, cx| {
            let Some(runtime) = reg.workspaces.get_mut(&entry.project) else {
                return;
            };
            if let Some(child) = runtime.session_mut(entry.child) {
                child.pending_permission = None;
            }
            let Some(parent) = runtime
                .sessions
                .iter_mut()
                .find(|s| !s.ephemeral && s.chat_id == entry.parent_chat_id)
            else {
                return;
            };
            parent.delegation.active = parent.delegation.active.saturating_sub(1);
            model::finish_launch(&mut parent.messages, &entry.launch_call_id, outcome);
            routing::clear_routed_permission(parent, entry.child);
            let parent_id = parent.local_id;
            reg.persist_live_session_inner(&entry.project, parent_id, cx);
        });
    }
}

/// Adds the run's block to the delegating chat: its agent's own `delegate_task` call when the
/// chat shows it, otherwise a call of CresoEdit's own. Returns the block's call id.
fn add_launch(
    session: &mut AgentSessionState,
    run_id: u64,
    info: creso_agents::SubagentInfo,
    task: &str,
) -> String {
    if let Some(call_id) = model::claim_parent_call(&mut session.messages, &info, task) {
        return call_id;
    }
    let launch = model::synthetic_launch(run_id, info);
    let call_id = launch.call_id.clone();
    if let Some(message) = session.ensure_streaming_assistant() {
        message.tool_calls.push(launch);
    }
    call_id
}
