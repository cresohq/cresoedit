mod mcp;

use creso_agents::{AgentPlan, SubagentBlock, ToolCallInfo, ToolCallStatus};

pub(super) use self::mcp::{chat_label, describe_mcp_call, mcp_arguments_display, shared_mcp_tool};

/// Label for the agent-chat account chip: prefer a set profile name over the email hint.
pub(super) use creso_ui_agents::agent_panel::account_menu::profile_chip_label as chat_profile_chip_label;

/// When a message was sent, relative to the current local day (`14:32`, `Yesterday 09:05`).
pub(super) fn message_time(secs: u64, twelve_hour: bool) -> String {
    creso_ui_shared::clock_format::message_time_label(
        secs,
        &jiff::ZonedDateTime::now(),
        twelve_hour,
    )
}

pub(super) fn format_queue_preview(text: &str, attachment_count: usize) -> String {
    let single_line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single_line.chars();
    let preview: String = chars.by_ref().take(90).collect();
    let truncated = if chars.next().is_some() {
        format!("{preview}…")
    } else {
        preview
    };
    if attachment_count == 0 {
        truncated
    } else if truncated.is_empty() {
        tr!("agents.formatting.attachment_s", attachment_count)
    } else {
        tr!("agents.formatting.ctx", truncated, attachment_count)
    }
}

pub(super) fn truncate_plan_overview(text: &str) -> String {
    const MAX_CHARS: usize = 120;
    let mut chars = text.chars();
    let preview: String = chars.by_ref().take(MAX_CHARS).collect();
    if chars.next().is_some() {
        format!("{preview}…")
    } else {
        preview
    }
}

/// Soft preview height for collapsed own prompts (~5 lines at chat body size).
pub(super) const USER_MESSAGE_COLLAPSE_MAX_HEIGHT_PX: f32 = 80.0;

const USER_MESSAGE_COLLAPSE_MAX_LINES: usize = 5;
const USER_MESSAGE_COLLAPSE_MAX_CHARS: usize = 360;

/// Whether an own chat prompt is long enough to start collapsed with a Show more control.
pub(super) fn user_message_is_collapsible(text: &str) -> bool {
    let text = text.trim_end();
    if text.is_empty() {
        return false;
    }
    text.chars().count() > USER_MESSAGE_COLLAPSE_MAX_CHARS
        || text.lines().count() > USER_MESSAGE_COLLAPSE_MAX_LINES
}

pub(super) fn plan_step_count(plan: &AgentPlan) -> usize {
    if plan.phases.is_empty() {
        plan.todos.len()
    } else {
        plan.phases.iter().map(|phase| phase.todos.len()).sum()
    }
}

/// Row title of a tool call. `mcp_servers` are the labels of the session's MCP servers by key.
pub(super) fn describe_tool_call(tc: &ToolCallInfo, mcp_servers: &[(String, String)]) -> String {
    if let Some(mcp) = &tc.mcp {
        return describe_mcp_call(mcp, mcp_servers);
    }
    let name = tc.name.trim();
    let summary = tc.summary.trim();
    if is_command_execution(name) {
        return command_text(summary)
            .unwrap_or_else(|| tr!("agents.formatting.command"))
            .to_owned();
    }
    match (name.is_empty(), summary.is_empty()) {
        (false, false) if !summary.eq_ignore_ascii_case(name) => {
            if summary.starts_with(name) {
                summary.to_owned()
            } else {
                format!("{name}: {summary}")
            }
        }
        (_, false) => summary.to_owned(),
        (false, true) => name.to_owned(),
        (true, true) => tc
            .touched_files
            .first()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map_or_else(
                || String::from(tr!("agents.formatting.step")),
                |f| tr!("agents.formatting.file", f),
            ),
    }
}

fn is_command_execution(name: &str) -> bool {
    [
        "commandExecution",
        "command execution",
        "command_execution",
        "command-execution",
    ]
    .iter()
    .any(|kind| name.eq_ignore_ascii_case(kind))
}

fn command_text(summary: &str) -> Option<&str> {
    let text = summary
        .split_once(':')
        .filter(|(prefix, _)| is_command_execution(prefix.trim()))
        .map_or(summary, |(_, command)| command.trim());
    (!text.is_empty() && !is_command_execution(text)).then_some(text)
}

/// Text panel above the output. MCP calls show their arguments instead.
pub(super) fn tool_call_detail(tc: &ToolCallInfo) -> Option<(&'static str, &str)> {
    if tc.mcp.is_some() {
        return None;
    }
    let name = tc.name.trim();
    let summary = tc.summary.trim();
    if is_command_execution(name) {
        command_text(summary).map(|command| (tr!("agents.formatting.command"), command))
    } else {
        (!summary.is_empty() && !summary.eq_ignore_ascii_case(name))
            .then_some((tr!("agents.formatting.details"), summary))
    }
}

/// Heading of a call's output panel: MCP calls show their result, or the error when they failed.
pub(super) fn tool_call_output_label(tc: &ToolCallInfo) -> &'static str {
    match (&tc.mcp, tc.status) {
        (None, _) => tr!("agents.formatting.output"),
        (Some(_), ToolCallStatus::Failed) => tr!("agents.shared.error"),
        (Some(_), _) => tr!("agents.formatting.result"),
    }
}

pub(super) fn tool_call_preview(description: &str) -> String {
    const MAX_CHARS: usize = 240;
    let first_line = description.lines().next().unwrap_or_default();
    let mut chars = first_line.chars();
    let mut preview: String = chars.by_ref().take(MAX_CHARS).collect();
    if chars.next().is_some() || first_line.len() < description.len() {
        preview.push('…');
    }
    preview
}

/// Short status for a group of plain tool calls. Failures stay visible while the group is active.
pub(super) fn summarize_tool_calls(calls: &[(usize, &ToolCallInfo)]) -> (String, ToolCallStatus) {
    summarize_statuses(calls.iter().map(|(_, call)| call.status))
}

fn summarize_statuses(statuses: impl Iterator<Item = ToolCallStatus>) -> (String, ToolCallStatus) {
    let (active, failed) = statuses.fold((0, 0), |(active, failed), status| match status {
        ToolCallStatus::Pending | ToolCallStatus::Running => (active + 1, failed),
        ToolCallStatus::Failed => (active, failed + 1),
        ToolCallStatus::Completed => (active, failed),
    });
    match (active, failed) {
        (0, 0) => (String::from(tr!("common.done")), ToolCallStatus::Completed),
        (0, failed) => (
            tr!("agents.formatting.failed", failed),
            ToolCallStatus::Failed,
        ),
        (active, 0) => (
            tr!("agents.formatting.active", active),
            ToolCallStatus::Running,
        ),
        (active, failed) => (
            tr!("agents.formatting.failed_active", failed, active),
            ToolCallStatus::Failed,
        ),
    }
}

/// Heading of a subagent block: `Subagent · Explore`, then its task when it adds something.
pub(super) fn subagent_heading(launch: &ToolCallInfo) -> (String, Option<String>) {
    let info = launch.subagent.clone().unwrap_or_default();
    let title = info.title();
    let task = [info.task.trim(), launch.summary.trim()]
        .into_iter()
        .find(|text| {
            !text.is_empty()
                && !text.eq_ignore_ascii_case(info.label.trim())
                && !generic_launch_title(text)
        })
        .map(tool_call_preview);
    (title, task)
}

/// Titles that only name the launch tool, not the task.
fn generic_launch_title(text: &str) -> bool {
    [
        "task",
        "agent",
        "subagent",
        "spawn_subagent",
        "run invoke_subagent",
    ]
    .iter()
    .any(|generic| text.eq_ignore_ascii_case(generic))
}

/// What a subagent did last: the title of its latest call, when it made one.
pub(super) fn subagent_activity(
    block: &SubagentBlock<'_>,
    mcp_servers: &[(String, String)],
) -> Option<String> {
    let (_, latest) = block.children.last()?;
    Some(tool_call_preview(&describe_tool_call(latest, mcp_servers)))
}

/// Header of the strip above the composer: `Subagent running`, `3 subagents running`.
pub(super) fn active_subagents_heading(count: usize) -> String {
    tr_n!("agents.formatting.subagents_running", count)
}

/// `1 tool call`, `3 tool calls`.
pub(super) fn tool_call_count(count: usize) -> String {
    tr_n!("agents.formatting.tool_calls", count)
}

#[cfg(test)]
mod tests;
