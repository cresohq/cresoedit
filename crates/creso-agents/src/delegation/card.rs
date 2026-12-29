//! How a delegated run shows up as a subagent card in the delegating chat.

use std::sync::Arc;

use crate::creso_mcp::CRESOEDIT_MCP_SERVER_KEY;
use crate::creso_mcp::delegation::{DelegationOutcome, DelegationStatus, TOOL_DELEGATE_TASK};
use crate::{
    ChatMessage, SubagentInfo, SubagentState, ToolCallInfo, ToolCallStatus, stop_orphaned_subagents,
};

/// Launch ids CresoEdit makes when the delegating agent's own tool call is not in the chat.
pub(super) const LAUNCH_PREFIX: &str = "creso-delegate-";

/// Characters of the task used to recognize the delegating agent's own tool call.
const TASK_MATCH_CHARS: usize = 48;

/// Subagent details of a delegated run's block.
#[must_use]
pub(super) fn launch_info(agent: &str, title: &str, task: &str) -> SubagentInfo {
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
pub(super) fn claim_parent_call(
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
pub(super) fn synthetic_launch(run_id: u64, info: SubagentInfo) -> ToolCallInfo {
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
pub(super) fn mirror_call(call: &ToolCallInfo, launch_call_id: &str) -> ToolCallInfo {
    let mut mirrored = call.clone();
    mirrored.call_id = format!("{launch_call_id}/{}", call.call_id);
    mirrored.parent_call_id = Some(call.parent_call_id.as_deref().map_or_else(
        || launch_call_id.to_owned(),
        |parent| format!("{launch_call_id}/{parent}"),
    ));
    mirrored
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
pub(super) fn finish_launch(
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

/// The subagent details of block `launch_call_id`.
fn launch_details<'a>(
    messages: &'a mut [Arc<ChatMessage>],
    launch_call_id: &str,
) -> Option<&'a mut SubagentInfo> {
    let is_launch = |call: &ToolCallInfo| call.call_id == launch_call_id;
    let message = messages
        .iter_mut()
        .rev()
        .find(|message| message.tool_calls.iter().any(is_launch))?;
    let calls = &mut Arc::make_mut(message).tool_calls;
    calls
        .iter_mut()
        .find(|call| is_launch(call))?
        .subagent
        .as_mut()
}

/// Names `agent` on block `launch_call_id`.
pub(super) fn rename_launch(messages: &mut [Arc<ChatMessage>], launch_call_id: &str, agent: &str) {
    if let Some(info) = launch_details(messages, launch_call_id) {
        agent.clone_into(&mut info.label);
        info.agent = Some(agent.to_owned());
    }
}

/// Shows on block `launch_call_id` that its run moved to `agent`, with `note` saying why.
pub(super) fn retarget_launch(
    messages: &mut [Arc<ChatMessage>],
    launch_call_id: &str,
    agent: &str,
    note: &str,
) {
    rename_launch(messages, launch_call_id, agent);
    if let Some(info) = launch_details(messages, launch_call_id) {
        info.state = Some(SubagentState::Running);
        info.answer = Some(note.to_owned());
    }
}

/// Ends the subagents that were working when the chat was saved: they ended with the app, and
/// nothing else would end their blocks.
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
    stop_orphaned_subagents(&mut messages);
    messages
}

#[cfg(test)]
mod tests;
