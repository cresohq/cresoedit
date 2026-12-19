//! Recognises the tool calls that start a subagent, per provider, and reads what they tell.

use serde_json::Value;

use crate::SubagentInfo;

/// Tool names that start a subagent across the ACP agents.
const LAUNCH_TOOL_NAMES: [&str; 6] = [
    "agent",
    "task",
    "subagent",
    "invoke_subagent",
    "spawn_subagent",
    "spawn_agent",
];

/// Input fields that name the kind of agent a launch starts.
const AGENT_TYPE_FIELDS: [&str; 4] = ["subagent_type", "agent_type", "agent", "TypeName"];

/// Whether this `tool_call` / `tool_call_update` starts a subagent.
pub(super) fn is_launch(update: &Value) -> bool {
    if update.pointer("/_meta/jetbrains/air/subagent") == Some(&Value::Bool(true)) {
        return true;
    }
    if tool_names(update).any(|name| {
        LAUNCH_TOOL_NAMES
            .iter()
            .any(|launch| name.eq_ignore_ascii_case(launch))
    }) {
        return true;
    }
    // Copilot, Qwen, and others: a call with a prompt and an agent type.
    let input = raw_input(update);
    input.and_then(|i| text(i, "prompt")).is_some()
        && AGENT_TYPE_FIELDS
            .iter()
            .any(|field| input.and_then(|i| text(i, field)).is_some())
}

/// Subagent details this update of a launch carries. Empty fields mean "unchanged".
pub(super) fn launch_info(update: &Value) -> SubagentInfo {
    let input = raw_input(update);
    let field = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| input.and_then(|i| text(i, name)))
            .map(str::to_owned)
    };
    let label = field(&["name", "Role", "subagent_type", "agent_type", "agent"])
        .filter(|label| !label.eq_ignore_ascii_case("self"))
        .unwrap_or_default();
    let task = field(&["description"])
        .or_else(|| cursor_task_title(update))
        .unwrap_or_default();
    let prompt = field(&["prompt", "Prompt"]);
    let answer = update
        .pointer("/rawOutput/content")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty() && background_agent_id_in(text).is_none())
        .map(str::to_owned);
    SubagentInfo {
        label,
        task,
        prompt,
        answer,
        state: None,
        agent: None,
    }
}

/// Child session the launch result names (`OpenCode` `rawOutput.metadata.sessionID`).
pub(super) fn launched_session(update: &Value) -> Option<&str> {
    update
        .pointer("/rawOutput/metadata/sessionID")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
}

/// Copilot's background launch result: `Agent started in background with agent_id: <id>.`
pub(super) fn background_agent_id(update: &Value) -> Option<&str> {
    update
        .pointer("/rawOutput/content")
        .and_then(Value::as_str)
        .and_then(background_agent_id_in)
}

fn background_agent_id_in(text: &str) -> Option<&str> {
    let (_, rest) = text.split_once("started in background with agent_id:")?;
    let id = rest
        .trim()
        .trim_end_matches('.')
        .split_whitespace()
        .next()?;
    (!id.is_empty()).then_some(id)
}

/// Claude's `SubagentHandback` call, which carries the subagent's report.
pub(super) fn handback_message(update: &Value) -> Option<&str> {
    let is_handback = tool_names(update).any(|name| name == "SubagentHandback");
    if !is_handback {
        return None;
    }
    update
        .pointer("/rawInput/message")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
}

/// Every name the update gives its tool.
fn tool_names(update: &Value) -> impl Iterator<Item = &str> {
    [
        update.pointer("/_meta/claudeCode/toolName"),
        update.get("name"),
        update.get("toolName"),
        update.pointer("/rawInput/_toolName"),
        update.get("title"),
    ]
    .into_iter()
    .flatten()
    .filter_map(Value::as_str)
}

fn raw_input(update: &Value) -> Option<&Value> {
    update
        .get("rawInput")
        .or_else(|| update.get("args"))
        .filter(|input| input.is_object())
}

fn text<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

/// Cursor titles its launches `Task: <description>`.
fn cursor_task_title(update: &Value) -> Option<String> {
    let title = update.get("title").and_then(Value::as_str)?;
    title
        .strip_prefix("Task: ")
        .map(str::trim)
        .filter(|task| !task.is_empty())
        .map(str::to_owned)
}
