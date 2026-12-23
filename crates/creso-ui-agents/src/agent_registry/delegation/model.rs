//! GPUI-free parts of delegated runs: which runs are going on, how a run shows up as a subagent
//! block in the delegating chat, how its permission requests are routed, and what it returns.

use super::history::{History, Reply};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use crate::agent_panel::AgentSessionState;
use creso_agents::creso_mcp::CRESOEDIT_MCP_SERVER_KEY;
use creso_agents::creso_mcp::delegation::{
    DelegateRequest, DelegationOutcome, DelegationStatus, ResolvedTarget, TOOL_DELEGATE_TASK,
};
use creso_agents::{
    AccountProfile, ChatMessage, ChatMessageRole, LocalSessionId, PermissionRequest, SubagentInfo,
    SubagentState, ToolCallInfo, ToolCallStatus, collect_chat_edited_files,
};

/// Launch ids CresoEdit makes when the delegating agent's own tool call is not in the chat.
pub const LAUNCH_PREFIX: &str = "creso-delegate-";

/// Request ids of permission prompts a subagent raised, as shown in the delegating chat.
const ROUTE_PREFIX: &str = "creso-delegate:";

/// Characters of the task used to recognize the delegating agent's own tool call.
const TASK_MATCH_CHARS: usize = 48;

/// Delegation state of one session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionDelegation {
    /// The user let this chat's agent delegate (the per-chat switch, saved with the chat).
    pub enabled: bool,
    /// Keep a parent connected between turns while its children work.
    pub active: usize,
    /// Automatic notifications awaiting an idle turn.
    pub wake: Option<String>,
    /// Set on the hidden session that runs a delegated subtask.
    pub child: Option<ChildLink>,
    /// The agent already has the full delegation guidance (in its system prompt or an earlier
    /// message); later messages only carry the short reminder.
    pub guidance_sent: bool,
}

impl SessionDelegation {
    /// A chat's own setting, as stored.
    #[must_use]
    pub const fn enabled(enabled: bool) -> Self {
        Self {
            enabled,
            active: 0,
            wake: None,
            child: None,
            guidance_sent: false,
        }
    }
}

/// What a run may still try when its agent hits its usage limit.
#[derive(Debug, Clone, Default)]
pub struct RunFallback {
    /// The task, while it may still be retried once on another target.
    pub request: Option<DelegateRequest>,
    /// Target ids the task already ran on.
    pub tried: Vec<String>,
    /// How CresoEdit picked the agent, reported with the result.
    pub note: Option<String>,
    /// A first run of a `delegate_task` call: a usage limit retries it or ends it as skipped.
    /// Follow-ups keep their failure.
    pub retryable: bool,
}

/// What ties a hidden subagent session to the chat that delegated to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildLink {
    /// Reject permission requests before considering any auto-approval policy.
    pub read_only: bool,
    /// Run id.
    pub run_id: u64,
    /// Chat that delegated.
    pub parent_chat_id: String,
    /// Tool call in that chat that shows the run.
    pub launch_call_id: String,
    /// Which agent runs (`Codex · Work · gpt-5`).
    pub agent: String,
}

/// One delegated run in progress.
#[derive(Debug)]
pub struct RunEntry {
    /// Run id.
    pub run_id: u64,
    /// Hidden session that does the work.
    pub child: LocalSessionId,
    /// Project the delegating chat belongs to (canonical workspace path).
    pub project: PathBuf,
    /// Chat that delegated.
    pub parent_chat_id: String,
    /// Tool call in that chat that shows the run.
    pub launch_call_id: String,
    /// The agent that runs.
    pub target: ResolvedTarget,
    /// Where the result goes (the waiting MCP call).
    pub(super) reply: Option<Reply>,
    pub(super) started: Instant,
    pub(super) read_only: bool,
    pub(super) background: bool,
    pub(super) role: Option<String>,
    pub(super) first_message: usize,
    pub(super) initial_tokens: u64,
    pub(super) initial_cost: f64,
    pub(super) fallback: RunFallback,
}

/// The delegated runs going on across all chats.
#[derive(Debug, Default)]
pub struct DelegationBook {
    next_id: u64,
    pub(super) runs: Vec<RunEntry>,
    pub(super) history: History,
}

impl DelegationBook {
    /// Runs going on.
    #[must_use]
    pub const fn running(&self) -> usize {
        self.runs.len()
    }

    /// Whether another run may start under `max_parallel`.
    #[must_use]
    pub fn can_start(&self, max_parallel: u32) -> bool {
        u32::try_from(self.runs.len()).is_ok_and(|running| running < max_parallel)
    }

    /// A fresh run id.
    pub fn next_run_id(&mut self) -> u64 {
        if self.next_id == 0 {
            // Avoid reusing ids persisted in an earlier chat after a restart.
            self.next_id = crate::agent_registry::open_order::now_epoch_ms();
        }
        self.next_id = self.next_id.wrapping_add(1);
        self.next_id
    }

    /// Records a started run.
    pub fn insert(&mut self, entry: RunEntry) {
        self.runs.push(entry);
    }

    /// Removes and returns run `run_id`; `None` when it already ended.
    pub fn take(&mut self, run_id: u64) -> Option<RunEntry> {
        let index = self.runs.iter().position(|run| run.run_id == run_id)?;
        Some(self.runs.remove(index))
    }

    /// The run done by hidden session `child`.
    #[must_use]
    pub fn run_of_child(&self, child: LocalSessionId) -> Option<&RunEntry> {
        self.runs.iter().find(|run| run.child == child)
    }

    /// Runs a chat started.
    #[must_use]
    pub fn runs_of_chat(&self, project: &Path, chat_id: &str) -> Vec<u64> {
        self.runs
            .iter()
            .filter(|run| run.project == project && run.parent_chat_id == chat_id)
            .map(|run| run.run_id)
            .collect()
    }

    /// Runs in `project` whose delegating chat or subagent session is gone. `is_live` tells
    /// whether the chat with the given id and the given subagent session still exist.
    #[must_use]
    pub fn orphaned_runs(
        &self,
        project: &Path,
        is_live: impl Fn(&str, LocalSessionId) -> bool,
    ) -> Vec<u64> {
        self.runs
            .iter()
            .filter(|run| run.project == project && !is_live(&run.parent_chat_id, run.child))
            .map(|run| run.run_id)
            .collect()
    }

    /// The run a chat's subagent block `launch_call_id` shows.
    #[must_use]
    pub fn run_of_launch(
        &self,
        project: &Path,
        chat_id: &str,
        launch_call_id: &str,
    ) -> Option<u64> {
        self.runs
            .iter()
            .find(|run| {
                run.project == project
                    && run.parent_chat_id == chat_id
                    && run.launch_call_id == launch_call_id
            })
            .map(|run| run.run_id)
    }
}

/// A provider may refresh its account hint while a session is connected.
pub(super) fn same_account(before: &ResolvedTarget, after: &ResolvedTarget) -> bool {
    before.id == after.id
        && before.provider == after.provider
        && match (&before.profile, &after.profile) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.id == b.id
                    && a.config_dir == b.config_dir
                    && a.uses_api_key() == b.uses_api_key()
                    && a.ollama == b.ollama
                    && custom_server_access(a) == custom_server_access(b)
            }
            _ => false,
        }
}

/// Address of the custom server `profile` runs on and whether it has a key: a server keeps its
/// profile when these change in Settings.
fn custom_server_access(profile: &AccountProfile) -> Option<(&str, bool)> {
    let server = profile.custom_server.as_ref()?;
    Some((&server.base_url, server.has_api_key))
}

/// Subagent details of a delegated run's block.
#[must_use]
pub fn launch_info(agent: &str, title: &str, task: &str) -> SubagentInfo {
    SubagentInfo {
        label: agent.to_owned(),
        task: title.to_owned(),
        prompt: Some(task.to_owned()),
        answer: None,
        state: Some(SubagentState::Running),
        agent: Some(agent.to_owned()),
    }
}

/// Turns the delegating agent's own `delegate_task` call into the run's block.
///
/// Picks the newest such call that has not launched a run yet, preferring one whose arguments hold `task`. Returns
/// its id, or `None` when the chat shows no such call (the caller adds its own launch then).
pub fn claim_parent_call(
    messages: &mut [Arc<ChatMessage>],
    info: &SubagentInfo,
    task: &str,
) -> Option<String> {
    let needle = task_needle(task);
    let mut fallback: Option<(usize, usize)> = None;
    let mut chosen: Option<(usize, usize)> = None;
    'messages: for (message_index, message) in messages.iter().enumerate().rev() {
        for (call_index, call) in message.tool_calls.iter().enumerate().rev() {
            if !is_unclaimed_delegate_call(call) {
                continue;
            }
            let matches_task = call
                .mcp
                .as_ref()
                .and_then(|mcp| mcp.arguments.as_deref())
                .is_some_and(|arguments| !needle.is_empty() && arguments.contains(&needle));
            if matches_task {
                chosen = Some((message_index, call_index));
                break 'messages;
            }
            fallback.get_or_insert((message_index, call_index));
        }
    }
    let (message_index, call_index) = chosen.or(fallback)?;
    let message = messages.get_mut(message_index)?;
    let call = Arc::make_mut(message).tool_calls.get_mut(call_index)?;
    call.subagent = Some(info.clone());
    Some(call.call_id.clone())
}

fn is_unclaimed_delegate_call(call: &ToolCallInfo) -> bool {
    let named = call.mcp.as_ref().is_some_and(|mcp| {
        mcp.server == CRESOEDIT_MCP_SERVER_KEY && mcp.tool == TOOL_DELEGATE_TASK
    }) || call.name == format!("mcp__{CRESOEDIT_MCP_SERVER_KEY}__{TOOL_DELEGATE_TASK}");
    named
        && call.subagent.is_none()
        && matches!(
            call.status,
            ToolCallStatus::Pending | ToolCallStatus::Running
        )
}

/// The start of `task` as it appears inside JSON-encoded arguments.
fn task_needle(task: &str) -> String {
    let start: String = task.trim().chars().take(TASK_MATCH_CHARS).collect();
    serde_json::to_string(&start)
        .ok()
        .and_then(|quoted| {
            quoted
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
                .map(str::to_owned)
        })
        .unwrap_or_default()
}

/// The block CresoEdit adds when the delegating agent's own call is not in the chat.
#[must_use]
pub fn synthetic_launch(run_id: u64, info: SubagentInfo) -> ToolCallInfo {
    ToolCallInfo {
        call_id: format!("{LAUNCH_PREFIX}{run_id}"),
        name: String::from(TOOL_DELEGATE_TASK),
        summary: info.task.clone(),
        status: ToolCallStatus::Running,
        subagent: Some(info),
        ..ToolCallInfo::default()
    }
}

/// A subagent's tool call as shown inside its block in the delegating chat. Ids get the launch
/// id as prefix so they never collide with the delegating agent's own calls.
#[must_use]
pub fn mirror_call(call: &ToolCallInfo, launch_call_id: &str) -> ToolCallInfo {
    let mut mirrored = call.clone();
    mirrored.call_id = format!("{launch_call_id}/{}", call.call_id);
    mirrored.parent_call_id = Some(call.parent_call_id.as_deref().map_or_else(
        || launch_call_id.to_owned(),
        |parent| format!("{launch_call_id}/{parent}"),
    ));
    mirrored
}

/// A subagent's permission request as shown in the delegating chat: labeled with the agent, and
/// with a request id that routes the answer back to the subagent.
#[must_use]
pub fn route_permission(
    request: &PermissionRequest,
    child: LocalSessionId,
    agent: &str,
) -> PermissionRequest {
    let mut routed = request.clone();
    routed.request_id = format!("{ROUTE_PREFIX}{child}:{}", request.request_id);
    routed.title = format!("Subagent {agent}: {}", request.title);
    routed
}

/// The subagent session and its own request id behind a routed request id.
#[must_use]
pub fn parse_routed_permission(request_id: &str) -> Option<(LocalSessionId, &str)> {
    let rest = request_id.strip_prefix(ROUTE_PREFIX)?;
    let (child, original) = rest.split_once(':')?;
    Some((child.parse().ok()?, original))
}

/// Whether `request` in the delegating chat came from subagent session `child`.
#[must_use]
pub fn is_routed_from(request: &PermissionRequest, child: LocalSessionId) -> bool {
    parse_routed_permission(&request.request_id).is_some_and(|(from, _)| from == child)
}

pub(super) fn resume_launch(messages: &mut [Arc<ChatMessage>], id: &str, message: &str) {
    if let Some(row) = messages
        .iter_mut()
        .rev()
        .find(|m| m.tool_calls.iter().any(|c| c.call_id == id))
        && let Some(info) = Arc::make_mut(row)
            .tool_calls
            .iter_mut()
            .find(|c| c.call_id == id)
            .and_then(|c| c.subagent.as_mut())
    {
        info.state = Some(SubagentState::Running);
        let text = info.answer.get_or_insert_default();
        text.push_str("\n\nFollow-up\n");
        text.push_str(message);
    }
}

/// Shows how a run ended on its block in the delegating chat.
pub fn finish_launch(
    messages: &mut [Arc<ChatMessage>],
    launch_call_id: &str,
    outcome: &DelegationOutcome,
) {
    let Some(message) = messages.iter_mut().rev().find(|message| {
        message
            .tool_calls
            .iter()
            .any(|call| call.call_id == launch_call_id)
    }) else {
        return;
    };
    let Some(call) = Arc::make_mut(message)
        .tool_calls
        .iter_mut()
        .find(|call| call.call_id == launch_call_id)
    else {
        return;
    };
    let state = match outcome.status {
        DelegationStatus::Completed => SubagentState::Completed,
        DelegationStatus::Failed | DelegationStatus::TimedOut => SubagentState::Failed,
        DelegationStatus::Cancelled => SubagentState::Stopped,
        DelegationStatus::Skipped => SubagentState::Skipped,
    };
    let answer = outcome
        .answer
        .clone()
        .or_else(|| outcome.error.clone())
        .filter(|text| !text.trim().is_empty());
    if let Some(info) = call.subagent.as_mut() {
        info.state = Some(state);
        if let Some(answer) = answer {
            if let Some(previous) = &mut info.answer {
                previous.push_str("\n\n");
                previous.push_str(&answer);
            } else {
                info.answer = Some(answer);
            }
        }
    }
    // CresoEdit's own launch has no agent call that would end it.
    if call.call_id.starts_with(LAUNCH_PREFIX) {
        call.status = if outcome.is_error() {
            ToolCallStatus::Failed
        } else {
            ToolCallStatus::Completed
        };
    }
    // Calls the subagent left running end with it.
    let prefix = format!("{launch_call_id}/");
    let calls = &mut Arc::make_mut(message).tool_calls;
    for child in calls.iter_mut().filter(|call| {
        call.call_id.starts_with(&prefix)
            && matches!(
                call.status,
                ToolCallStatus::Pending | ToolCallStatus::Running
            )
    }) {
        child.status = ToolCallStatus::Failed;
    }
}

/// Shows on block `launch_call_id` that its run moved to `agent`, with `note` saying why.
pub fn retarget_launch(
    messages: &mut [Arc<ChatMessage>],
    launch_call_id: &str,
    agent: &str,
    note: &str,
) {
    let Some(message) = messages.iter_mut().rev().find(|message| {
        message
            .tool_calls
            .iter()
            .any(|call| call.call_id == launch_call_id)
    }) else {
        return;
    };
    if let Some(info) = Arc::make_mut(message)
        .tool_calls
        .iter_mut()
        .find(|call| call.call_id == launch_call_id)
        .and_then(|call| call.subagent.as_mut())
    {
        agent.clone_into(&mut info.label);
        info.agent = Some(agent.to_owned());
        info.state = Some(SubagentState::Running);
        info.answer = Some(note.to_owned());
    }
}

/// Ends the blocks of delegated runs that were going on when the chat was saved: their runs
/// ended with the app, and nothing else would end the blocks.
#[must_use]
pub fn settle_interrupted_runs(mut messages: Vec<Arc<ChatMessage>>) -> Vec<Arc<ChatMessage>> {
    for message in &mut messages {
        let launches: Vec<String> = message
            .tool_calls
            .iter()
            .filter(|call| {
                call.subagent.as_ref().is_some_and(|info| {
                    info.agent.is_some() && info.state == Some(SubagentState::Running)
                })
            })
            .map(|call| call.call_id.clone())
            .collect();
        for launch_call_id in launches {
            let outcome = DelegationOutcome {
                status: DelegationStatus::Cancelled,
                ..DelegationOutcome::rejected("CresoEdit quit while the subagent was working.")
            };
            finish_launch(std::slice::from_mut(message), &launch_call_id, &outcome);
        }
    }
    messages
}

/// Whether connected chat `session` started with other delegation tools than it now wants
/// (`active`: delegation is on in Settings) and can reconnect without losing anything.
#[must_use]
pub fn delegation_restart_due(session: &AgentSessionState, active: bool) -> bool {
    session.mcp.delegate_wanted != (active && session.delegation.enabled)
        && !session.ephemeral
        && session.target.is_none()
        && session.can_park_subprocess()
        && session.pending_permission.is_none()
        && session.pending_plan.is_none()
        && (session.remote_session_id.is_some() || session.messages.is_empty())
}

/// The subagent's final answer and the files it changed (relative to `cwd` when inside it).
#[must_use]
pub fn child_result(messages: &[Arc<ChatMessage>], cwd: &Path) -> (Option<String>, Vec<String>) {
    let answer = messages
        .iter()
        .rfind(|message| message.role == ChatMessageRole::Assistant)
        .map(|message| message.text.trim().to_owned())
        .filter(|text| !text.is_empty());
    let files = collect_chat_edited_files(messages.iter().map(AsRef::as_ref), cwd)
        .into_iter()
        .map(|path| {
            path.strip_prefix(cwd)
                .map_or_else(|_| path.clone(), Path::to_path_buf)
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    (answer, files)
}

/// Builds the result of a run that ended with `status`.
#[must_use]
pub fn outcome(
    target: &ResolvedTarget,
    status: DelegationStatus,
    result: (Option<String>, Vec<String>),
    error: Option<String>,
) -> DelegationOutcome {
    let (answer, changed_files) = result;
    DelegationOutcome {
        status,
        agent: target.label(),
        target: target.id.clone(),
        answer,
        changed_files,
        error,
        details: creso_agents::creso_mcp::delegation::RunDetails::default(),
    }
}

#[cfg(test)]
pub(super) mod tests;
