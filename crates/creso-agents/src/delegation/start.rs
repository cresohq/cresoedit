//! Starting a delegated run: checks, choice of the agent, launch options, and the card.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_core::agent_delegation::AgentDelegationSettings;
use serde_json::{Value, json};
use tracing::info;

use super::book::{RunEntry, RunFallback};
use super::card::{LAUNCH_PREFIX, claim_parent_call, finish_launch, launch_info, synthetic_launch};
use super::control::control;
use super::history::Reply;
use super::host::{ChildSession, DelegationHost, DelegationSession, Timer};
use super::knowledge::target_problems;
use super::{ChildLink, targets};
use crate::creso_mcp::delegation::{
    DelegateRequest, DelegationOutcome, DelegationRequest, ResolvedTarget, SelectError,
    SelectionContext, select_target, subagent_prompt,
};
use crate::thinking::config_with_thinking;
use crate::{
    ApprovalMode, LocalSessionId, ProviderId, SessionAccess, SessionLaunchSpec, SubagentInfo,
};

/// One delegation tool call from a chat's agent.
#[derive(Debug)]
pub struct DelegationCall {
    /// Project the calling chat belongs to, as the host keys it.
    pub project: PathBuf,
    /// Calling chat.
    pub chat_id: String,
    /// The checked call arguments.
    pub request: DelegationRequest,
    /// Current delegation settings.
    pub settings: AgentDelegationSettings,
    /// Receives the result once the run ends.
    pub reply: async_channel::Sender<Result<Value, String>>,
}

/// What a new run needs from the delegating chat.
pub(super) struct ParentInfo {
    pub(super) provider: ProviderId,
    cwd: PathBuf,
    full_auto: bool,
    approval: Option<ApprovalMode>,
    run_env: Vec<(String, String)>,
}

/// Starts a delegated run for `call`, or acts on an earlier one. The reply channel gets the
/// result when the run ends, or at once when the call is refused.
pub fn start<H: DelegationHost>(host: &mut H, mut call: DelegationCall) {
    if let DelegationRequest::Start(request) = &mut call.request {
        request.apply_role(&call.settings);
    }
    let reply = call.reply.clone();
    if let Err(outcome) = try_start(host, call) {
        let _ = reply.try_send(Ok(outcome.to_json()));
    }
}

fn try_start<H: DelegationHost>(
    host: &mut H,
    call: DelegationCall,
) -> Result<(), Box<DelegationOutcome>> {
    let rejected = |error: String| Box::new(DelegationOutcome::rejected(error));
    let DelegationCall {
        project,
        chat_id,
        request,
        settings,
        reply,
    } = call;
    if !settings.is_active() {
        return Err(rejected(
            "Delegation is turned off in Settings → Delegation.".into(),
        ));
    }
    if host.profiles().is_none() {
        return Err(rejected("Agent registry unavailable.".into()));
    }
    let parent = delegating_parent(host, &project, &chat_id)?;
    let request = match request {
        DelegationRequest::Start(request) => request,
        other => {
            return control(host, &project, &chat_id, other, &settings, reply).map_err(rejected);
        }
    };
    if let Some(book) = host.book()
        && !book.can_start(settings.max_parallel)
    {
        return Err(rejected(format!(
            "{} delegated subagents are already running (limit {}). Wait for one to finish.",
            book.running(),
            settings.max_parallel
        )));
    }
    let targets = targets(host, &settings);
    let problems = target_problems(host.knowledge(), (host.now(), host.time()));
    let known = |target: &ResolvedTarget| problems.of(target);
    let context = SelectionContext {
        chat_provider: Some(parent.provider),
        settings: &settings,
        problem: &known,
        tried: &[],
    };
    let (target, note) = match select_target(&targets, &request, &context) {
        Ok(selection) => (selection.target.clone(), selection.note),
        Err(SelectError::Rejected(error)) => return Err(rejected(error)),
        Err(SelectError::Skipped(reason)) => {
            show_skipped_launch(host, &project, &chat_id, &request, &reason);
            return Err(Box::new(DelegationOutcome::skipped(reason)));
        }
    };
    let fallback = RunFallback {
        request: Some(request.clone()),
        tried: vec![target.id.clone()],
        note,
        retryable: true,
    };
    let spec = launch_spec(host, &project, &parent, &target, &request)?;
    let run_id = host.book_mut().next_run_id();
    let run = NewRun {
        project: &project,
        chat_id: &chat_id,
        run_id,
        target: &target,
        request: &request,
        parent,
        card: None,
    };
    let (child, launch_call_id) = spawn_run(host, spec, run)
        .map_err(|error| Box::new(DelegationOutcome::failed(&target, error)))?;
    info!(run_id, child, agent = %target.label(), "Started delegated subagent");
    let entry = RunEntry {
        run_id,
        child,
        project,
        parent_chat_id: chat_id,
        launch_call_id,
        target,
        started: host.now(),
        limit: Duration::from_secs(settings.timeout_secs()),
        reply: None,
        read_only: request.read_only,
        role: request.role,
        background: request.background,
        first_message: 0,
        initial_tokens: 0,
        initial_cost: 0.0,
        fallback,
    };
    record_run(host, entry, reply);
    Ok(())
}

/// How the CLI of a run starts.
pub(super) fn launch_spec<H: DelegationHost>(
    host: &H,
    project: &Path,
    parent: &ParentInfo,
    target: &ResolvedTarget,
    request: &DelegateRequest,
) -> Result<SessionLaunchSpec, Box<DelegationOutcome>> {
    let failed = |error: String| Box::new(DelegationOutcome::failed(target, error));
    let profiles = host
        .profiles()
        .ok_or_else(|| failed("Agent registry unavailable.".into()))?;
    let binary = host.binary(target.provider).ok_or_else(|| {
        failed(format!(
            "{} CLI is not installed — install it in Settings → Providers.",
            target.provider.display_name()
        ))
    })?;
    // The subagent never gets broader rights than the chat that delegated to it.
    let approval_mode = if request.read_only {
        ApprovalMode::Ask
    } else if parent.full_auto {
        ApprovalMode::AutoApprove
    } else {
        let project_mode = || profiles.approval_mode_for_workspace(project);
        parent.approval.unwrap_or_else(project_mode)
    };
    Ok(SessionLaunchSpec {
        provider: target.provider,
        binary,
        profile: target.profile.clone(),
        cwd: parent.cwd.clone(),
        resume_remote_id: None,
        initial_model: target.model.clone(),
        initial_config: config_with_thinking(BTreeMap::new(), target.effort.as_ref(), &[]),
        approval_mode,
        codex_network_access: !request.read_only
            && (parent.full_auto || profiles.codex_network_access),
        oneshot_text: false,
        access: if request.read_only {
            SessionAccess::ReadOnly
        } else {
            SessionAccess::for_chat(parent.full_auto)
        },
        extra_env: host.launch_env(project, &parent.run_env),
        restore_cwd: None,
        // No MCP servers: a subagent cannot delegate further.
        mcp_servers: Vec::new(),
        system_instructions: None,
        prompt_suggestions: false,
    })
}

/// The delegating chat, when it may delegate.
pub(super) fn delegating_parent<H: DelegationHost>(
    host: &H,
    project: &Path,
    chat_id: &str,
) -> Result<ParentInfo, Box<DelegationOutcome>> {
    let rejected = |error: &str| Box::new(DelegationOutcome::rejected(error));
    let chat = host
        .chat(project, chat_id)
        .ok_or_else(|| rejected("The delegating chat is not open."))?;
    if !chat.delegation().enabled {
        return Err(rejected("Delegation is turned off for this chat."));
    }
    if chat.delegation().child.is_some() || chat.is_remote() {
        return Err(rejected("This chat cannot delegate subtasks."));
    }
    Ok(ParentInfo {
        provider: chat.provider(),
        cwd: chat.cwd().to_path_buf(),
        full_auto: chat.full_auto(),
        approval: chat.approval(),
        run_env: chat.run_env().to_vec(),
    })
}

/// A run about to start.
pub(super) struct NewRun<'a> {
    pub(super) project: &'a Path,
    pub(super) chat_id: &'a str,
    pub(super) run_id: u64,
    pub(super) target: &'a ResolvedTarget,
    pub(super) request: &'a DelegateRequest,
    pub(super) parent: ParentInfo,
    /// Card of an earlier attempt to reuse.
    pub(super) card: Option<&'a str>,
}

/// Starts the hidden session and adds the run's card to the delegating chat (or reuses the one
/// of an earlier attempt). Returns the session id and the card's call id.
pub(super) fn spawn_run<H: DelegationHost>(
    host: &mut H,
    spec: SessionLaunchSpec,
    run: NewRun<'_>,
) -> Result<(LocalSessionId, String), String> {
    let NewRun {
        project,
        chat_id,
        run_id,
        target,
        request,
        parent,
        card,
    } = run;
    let agent = target.label();
    let session = ChildSession {
        parent_chat_id: chat_id.to_owned(),
        title: request.title.clone(),
        prompt: subagent_prompt(request),
        full_auto: parent.full_auto && !request.read_only,
        approval: (!request.read_only).then_some(parent.approval).flatten(),
        run_env: parent.run_env,
    };
    let child = host
        .spawn(project, spec, session)
        .map_err(|err| format!("Failed to start {}: {err}", target.provider.display_name()))?;
    let launch_call_id = card.map_or_else(
        || {
            let info = launch_info(&agent, &request.title, &request.task);
            host.chat_mut(project, chat_id).map_or_else(
                || format!("{LAUNCH_PREFIX}{run_id}"),
                |chat| add_launch(chat, run_id, info, &request.task),
            )
        },
        str::to_owned,
    );
    if let Some(session) = host.session_mut(project, child) {
        session.delegation_mut().child = Some(ChildLink {
            read_only: request.read_only,
            run_id,
            parent_chat_id: chat_id.to_owned(),
            launch_call_id: launch_call_id.clone(),
            agent,
        });
    }
    Ok((child, launch_call_id))
}

/// Records a run whose agent got its task and starts its time limit.
pub(super) fn record_run<H: DelegationHost>(host: &mut H, mut entry: RunEntry, reply: Reply) {
    let run_id = entry.run_id;
    let project = entry.project.clone();
    host.set_timer(Timer::Run(run_id), entry.limit);
    if let Some(parent) = host.chat_mut(&project, &entry.parent_chat_id) {
        parent.delegation_mut().active += 1;
    }
    if entry.background {
        let _ = reply.try_send(Ok(json!({"run_id":run_id,"status":"running"})));
    } else {
        entry.reply = Some(reply);
    }
    host.book_mut().insert(entry);
}

/// Adds the run's card to the delegating chat: its agent's own `delegate_task` call when the
/// chat shows it, otherwise a call of CresoEdit's own. Returns the card's call id.
fn add_launch(
    chat: &mut impl DelegationSession,
    run_id: u64,
    info: SubagentInfo,
    task: &str,
) -> String {
    if let Some(call_id) = claim_parent_call(chat.messages_mut(), &info, task) {
        return call_id;
    }
    let launch = synthetic_launch(run_id, info);
    let call_id = launch.call_id.clone();
    chat.add_call(launch);
    call_id
}

/// Shows a call no agent could run as a **Skipped** card with `reason` in the chat.
fn show_skipped_launch<H: DelegationHost>(
    host: &mut H,
    project: &Path,
    chat_id: &str,
    request: &DelegateRequest,
    reason: &str,
) {
    let run_id = host.book_mut().next_run_id();
    let label = request.role.as_deref().unwrap_or("delegate_task");
    if let Some(chat) = host.chat_mut(project, chat_id) {
        let mut info = launch_info(label, &request.title, &request.task);
        info.agent = None;
        let call_id = add_launch(chat, run_id, info, &request.task);
        finish_launch(
            chat.messages_mut(),
            &call_id,
            &DelegationOutcome::skipped(reason),
        );
        let local_id = chat.local_id();
        host.save(project, local_id);
    }
}
