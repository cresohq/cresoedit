use super::super::paths::{summarize_tool_args, truncate_tool_output};
use super::ensure_codex_assistant_message;
use creso_agents::{ChatMessage, ToolCallInfo, ToolCallStatus};
use serde_json::Value;
use std::collections::HashMap;
pub(super) fn append_codex_tool_call(
    payload: &Value,
    ts: Option<u64>,
    next_id: &mut u64,
    messages: &mut Vec<ChatMessage>,
    call_positions: &mut HashMap<String, (usize, usize)>,
) {
    let call_id = payload
        .get("call_id")
        .or_else(|| payload.get("id"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let name = payload
        .get("name")
        .or_else(|| payload.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("tool")
        .to_owned();
    let raw_args = payload
        .get("arguments")
        .or_else(|| payload.get("input"))
        .or_else(|| payload.get("action"))
        .cloned()
        .unwrap_or(Value::Null);
    let parsed_args = match &raw_args {
        Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or(raw_args),
        other => other.clone(),
    };
    let (summary, touched_files) = summarize_tool_args(&parsed_args);
    let _ = ensure_codex_assistant_message(messages, next_id, ts);
    let msg_idx = messages.len().saturating_sub(1);
    let Some(msg) = messages.get_mut(msg_idx) else {
        return;
    };
    let call_idx = msg.tool_calls.len();
    if !call_id.is_empty() {
        call_positions.insert(call_id.clone(), (msg_idx, call_idx));
    }
    msg.tool_calls.push(ToolCallInfo {
        call_id,
        name,
        summary,
        output: None,
        status: tool_status(payload, ""),
        touched_files,
        subagent: None,
        parent_call_id: None,
        mcp: None,
    });
}

fn tool_status(payload: &Value, output: &str) -> ToolCallStatus {
    let failed = matches!(
        payload.get("status").and_then(Value::as_str),
        Some("failed" | "error" | "cancelled")
    ) || payload.get("error").is_some_and(|e| !e.is_null())
        || payload.get("is_error") == Some(&Value::Bool(true))
        || output.starts_with("Error:")
        || output.starts_with("failed to ")
        || output.lines().take(6).any(|line| {
            line.strip_prefix("Process exited with code ")
                .or_else(|| line.strip_prefix("Exit code: "))
                .and_then(|s| s.trim().parse::<i32>().ok())
                .is_some_and(|n| n != 0)
        });
    if failed {
        ToolCallStatus::Failed
    } else {
        ToolCallStatus::Completed
    }
}

pub(super) fn apply_codex_tool_output(
    payload: &Value,
    messages: &mut [ChatMessage],
    call_positions: &HashMap<String, (usize, usize)>,
) {
    let Some(call_id) = payload.get("call_id").and_then(Value::as_str) else {
        return;
    };
    let Some(&(msg_idx, call_idx)) = call_positions.get(call_id) else {
        return;
    };
    let Some(call) = messages
        .get_mut(msg_idx)
        .and_then(|m| m.tool_calls.get_mut(call_idx))
    else {
        return;
    };
    let output = extract_codex_output_text(payload.get("output"));
    if tool_status(payload, output.as_deref().unwrap_or_default()) == ToolCallStatus::Failed {
        call.status = ToolCallStatus::Failed;
    }
    if let Some(output) = output {
        call.output = Some(truncate_tool_output(&output));
    }
}

fn extract_codex_output_text(output: Option<&Value>) -> Option<String> {
    match output? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Array(items) => {
            let parts: Vec<&str> = items
                .iter()
                .filter_map(|i| i.get("text").and_then(Value::as_str))
                .filter(|t| !t.is_empty())
                .collect();
            (!parts.is_empty()).then(|| parts.join("\n"))
        }
        Value::Object(_) => serde_json::to_string(output?)
            .inspect_err(|err| tracing::warn!(%err, "Could not serialize Codex tool output"))
            .ok(),
        _ => None,
    }
}
