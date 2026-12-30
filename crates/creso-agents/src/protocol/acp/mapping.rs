mod permission;

use std::path::PathBuf;

use serde_json::Value;

pub(super) use self::permission::map_permission_request;
use super::commands::parse_available_commands;
pub(super) use super::plan::{
    cursor_create_plan_result, cursor_todos_event, parse_cursor_create_plan, parse_plan_todos,
    todos_to_json,
};
use super::suggestions::{ParsedSuggestion, parse_prompt_suggestions};
use crate::protocol::{mcp_call, truncate_preview};
use crate::{
    AgentEvent, ConfigOption, ConfigOptionChoice, LocalSessionId, McpCall, ModelInfo, ToolCallInfo,
    ToolCallStatus, UsageSnapshot, clamp_chat_title,
};

pub(super) fn map_session_update(
    local_id: LocalSessionId,
    remote_session_id: &str,
    params: &Value,
) -> Option<AgentEvent> {
    let update = params.get("update").unwrap_or(params);
    match acp_update_kind(update) {
        "session_info_update" | "sessionInfoUpdate" => {
            let title = acp_title_update(params, remote_session_id)?;
            Some(acp_title_event(local_id, remote_session_id, title))
        }
        "agent_message_chunk" | "agentMessageChunk" => Some(AgentEvent::TextDelta {
            local_id,
            delta: extract_content_text(update)?,
        }),
        "agent_thought_chunk" | "agentThoughtChunk" => Some(AgentEvent::ThinkingDelta {
            local_id,
            delta: extract_content_text(update)?,
        }),
        "tool_call" | "tool_call_update" | "toolCall" | "toolCallUpdate" => {
            Some(AgentEvent::ToolCallUpdated {
                local_id,
                tool_call: parse_acp_tool_call(update),
            })
        }
        "config_option_update" | "configOptionsUpdate" => {
            let options = parse_acp_config_options(update);
            (!options.is_empty()).then_some(AgentEvent::ConfigOptionsUpdated { local_id, options })
        }
        "available_commands_update" | "availableCommandsUpdate" => {
            Some(AgentEvent::CommandsUpdated {
                local_id,
                commands: parse_available_commands(update).into(),
            })
        }
        "prompt_suggestions_update" | "promptSuggestionsUpdate" => {
            match parse_prompt_suggestions(update) {
                ParsedSuggestion::Suggested(text) => Some(AgentEvent::PromptSuggestionsUpdated {
                    local_id,
                    suggestion: Some(text),
                }),
                ParsedSuggestion::Cleared => Some(AgentEvent::PromptSuggestionsUpdated {
                    local_id,
                    suggestion: None,
                }),
                ParsedSuggestion::Unknown => None,
            }
        }
        "plan" => Some(AgentEvent::AcpPlanUpdated {
            local_id,
            todos: parse_plan_todos(update.get("entries")),
        }),
        _ => None,
    }
}

pub(super) fn session_usage_update(params: &Value) -> Option<&Value> {
    let update = params.get("update").unwrap_or(params);
    match acp_update_kind(update) {
        "usage_update" | "usageUpdate" | "token_usage" | "tokenUsage" => Some(update),
        _ => extract_usage_payload(update).or_else(|| extract_usage_payload(params)),
    }
}

pub(super) fn acp_title_event(
    local_id: LocalSessionId,
    remote_session_id: &str,
    title: &str,
) -> AgentEvent {
    AgentEvent::TitleUpdated {
        local_id,
        remote_session_id: remote_session_id.to_owned(),
        title: clamp_chat_title(title),
    }
}

pub(super) fn acp_update_kind(update: &Value) -> &str {
    update
        .get("sessionUpdate")
        .or_else(|| update.get("session_update"))
        .or_else(|| update.get("type"))
        .and_then(Value::as_str)
        .unwrap_or_default()
}

pub(super) fn acp_title_update<'a>(params: &'a Value, remote_session_id: &str) -> Option<&'a str> {
    let id = params
        .get("sessionId")
        .or_else(|| params.get("session_id"))?
        .as_str()?;
    let update = params.get("update").unwrap_or(params);
    if id == remote_session_id
        && matches!(
            acp_update_kind(update),
            "session_info_update" | "sessionInfoUpdate"
        )
    {
        return acp_title(update);
    }
    None
}

pub(super) fn acp_title(value: &Value) -> Option<&str> {
    value
        .get("title")?
        .as_str()
        .map(str::trim)
        .filter(|title| !title.is_empty())
}

fn extract_content_text(update: &Value) -> Option<String> {
    if let Some(content) = update.get("content") {
        if let Some(text) = content.get("text").and_then(Value::as_str) {
            return Some(text.to_owned());
        }
        if let Some(text) = content.as_str() {
            return Some(text.to_owned());
        }
    }
    update
        .get("text")
        .or_else(|| update.get("delta"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

fn parse_acp_tool_call(update: &Value) -> ToolCallInfo {
    let call_id = update
        .get("toolCallId")
        .or_else(|| update.get("tool_call_id"))
        .or_else(|| update.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("tool")
        .to_owned();
    let raw_name = update
        .get("kind")
        .or_else(|| update.get("toolName"))
        .or_else(|| update.get("tool_name"))
        .or_else(|| update.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "other");

    let (touched_files, has_diff_content) = extract_acp_touched_files(update);

    let raw_title = update
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "tool");

    let input_hint = update
        .get("rawInput")
        .or_else(|| update.get("raw_input"))
        .and_then(extract_tool_input_hint);

    let file_hint = touched_files.first().and_then(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .map(ToOwned::to_owned)
    });

    let summary = match (raw_title, input_hint, file_hint) {
        (Some(title), Some(hint), _) if !title.contains(&hint) && title.len() < 32 => {
            format!("{title}: {hint}")
        }
        (Some(title), _, _) => title.to_owned(),
        (None, Some(hint), _) => hint,
        (None, None, Some(file)) => file,
        (None, None, None) => String::new(),
    };

    let name = raw_name.map_or_else(
        || {
            if has_diff_content {
                String::from("Edit")
            } else {
                String::new()
            }
        },
        format_tool_kind_label,
    );

    // Updates carry only the fields that changed. A missing status maps to `Pending`, which
    // `ToolCallInfo::merge_update` treats as "keep the known status", so a title-only update
    // neither starts a call that waits for permission nor reopens a finished one.
    let missing_status = if is_update(update) {
        "pending"
    } else {
        "in_progress"
    };
    let status = match update
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or(missing_status)
    {
        "pending" => ToolCallStatus::Pending,
        "completed" | "done" | "success" => ToolCallStatus::Completed,
        "failed" | "error" | "rejected" => ToolCallStatus::Failed,
        _ => ToolCallStatus::Running,
    };

    let mut mcp = acp_mcp_call(update, raw_name, raw_title);
    let mut output = update
        .get("rawOutput")
        .or_else(|| update.get("raw_output"))
        .map(mcp_call::result_preview);
    // An MCP call named in this update shows its result right away. Without the name, the
    // result waits in the call until a merge finds the known MCP call.
    if output.is_none()
        && let Some(call) = mcp.as_mut().filter(|call| call.is_identified())
    {
        output = call.result.take();
    }

    ToolCallInfo {
        call_id,
        name,
        summary,
        output,
        status,
        touched_files,
        subagent: None,
        parent_call_id: None,
        mcp,
    }
}

/// MCP server through which Claude's ACP adapter runs its own built-in tools (`mcp__acp__Read`,
/// `mcp__acp__Bash`, ...). Calls to it are not MCP calls for the user.
const CLAUDE_ACP_BUILTIN_SERVER: &str = "acp";

/// The MCP server and tool of an ACP tool call, from Claude's `_meta.claudeCode.toolName`, the
/// tool name, or the title, with the arguments from `rawInput`.
fn acp_mcp_call(
    update: &Value,
    raw_name: Option<&str>,
    raw_title: Option<&str>,
) -> Option<McpCall> {
    let meta_name = update
        .pointer("/_meta/claudeCode/toolName")
        .and_then(Value::as_str);
    let arguments = update
        .get("rawInput")
        .or_else(|| update.get("raw_input"))
        .and_then(mcp_call::arguments_text);
    let result = content_text(update);
    let named = [meta_name, raw_name, raw_title]
        .into_iter()
        .flatten()
        .find_map(McpCall::from_tool_name);
    match named {
        Some(call) if call.server == CLAUDE_ACP_BUILTIN_SERVER => None,
        Some(call) => Some(McpCall {
            arguments,
            result,
            ..call
        }),
        // Claude's adapter sends the arguments and the result of a call in later updates that
        // do not repeat its name. They complete the call only if it is known as an MCP call.
        None if is_update(update) && (arguments.is_some() || result.is_some()) => Some(McpCall {
            arguments,
            result,
            ..McpCall::default()
        }),
        None => None,
    }
}

/// Whether the update changes a call announced before (`tool_call_update`).
fn is_update(update: &Value) -> bool {
    matches!(
        acp_update_kind(update),
        "tool_call_update" | "toolCallUpdate"
    )
}

/// Text of the `content` blocks of a tool call update (`{"type": "content", "content": {"type":
/// "text", ...}}`), where Claude's adapter puts a tool's result.
fn content_text(update: &Value) -> Option<String> {
    let mut text = String::new();
    let blocks = update
        .get("content")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(|item| item.pointer("/content/text").and_then(Value::as_str));
    for block in blocks {
        if !text.is_empty() {
            text.push('\n');
        }
        // Only the start is shown: a long result (a read file) is never copied whole.
        text.push_str(&truncate_preview(block, MAX_RESULT_CHARS));
        if text.chars().count() > MAX_RESULT_CHARS {
            break;
        }
    }
    let text = strip_code_fence(&text);
    (!text.is_empty()).then(|| truncate_preview(text, MAX_RESULT_CHARS))
}

/// The text inside a code fence that wraps all of it (Claude's adapter fences error messages).
fn strip_code_fence(text: &str) -> &str {
    let trimmed = text.trim();
    trimmed
        .strip_prefix("```")
        .and_then(|rest| rest.strip_suffix("```"))
        .and_then(|inner| inner.split_once('\n'))
        .map_or(trimmed, |(_, body)| body.trim())
}

/// Longest result text kept from content blocks, like other tool output previews.
const MAX_RESULT_CHARS: usize = 600;

fn extract_acp_touched_files(update: &Value) -> (Vec<PathBuf>, bool) {
    let mut touched_files = Vec::new();
    let mut push_path = |raw: &str| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let pb = PathBuf::from(trimmed);
        if !touched_files.contains(&pb) {
            touched_files.push(pb);
        }
    };
    if let Some(locations) = update.get("locations").and_then(Value::as_array) {
        for loc in locations {
            if let Some(p) = loc.get("path").and_then(Value::as_str) {
                push_path(p);
            }
        }
    }
    let mut has_diff_content = false;
    if let Some(content) = update.get("content").and_then(Value::as_array) {
        for item in content {
            if item.get("type").and_then(Value::as_str) == Some("diff") {
                has_diff_content = true;
                if let Some(p) = item.get("path").and_then(Value::as_str) {
                    push_path(p);
                }
            }
        }
    }
    if let Some(raw_input) = update.get("rawInput").or_else(|| update.get("raw_input")) {
        for key in [
            "path",
            "file_path",
            "filePath",
            "target_file",
            "targetFile",
            "TargetFile",
            "AbsolutePath",
            "notebook_path",
        ] {
            if let Some(p) = raw_input.get(key).and_then(Value::as_str) {
                push_path(p);
            }
        }
    }
    (touched_files, has_diff_content)
}

fn format_tool_kind_label(kind: &str) -> String {
    match kind {
        "read" | "read_file" => String::from("Read"),
        "edit" | "write" | "edit_file" | "write_file" => String::from("Edit"),
        "delete" => String::from("Delete"),
        "move" => String::from("Move"),
        "search" | "grep" | "find" => String::from("Search"),
        "execute" | "shell" | "run_command" => String::from("Run"),
        "fetch" | "web_search" => String::from("Web"),
        "think" => String::from("Think"),
        other => other.replace('_', " "),
    }
}

fn extract_tool_input_hint(raw_input: &Value) -> Option<String> {
    if let Some(s) = raw_input.as_str().map(str::trim).filter(|s| !s.is_empty()) {
        return Some(truncate_preview(s, 72));
    }
    for key in [
        "description",
        "command",
        "cmd",
        "query",
        "pattern",
        "glob",
        "path",
        "file_path",
        "filePath",
        "target_file",
        "url",
    ] {
        if let Some(val) = raw_input.get(key).and_then(Value::as_str) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(truncate_preview(trimmed, 72));
            }
        }
    }
    None
}

pub(super) fn parse_acp_models(value: &Value) -> Vec<ModelInfo> {
    let container = value.get("models").unwrap_or(value);
    let current = container
        .get("currentModelId")
        .or_else(|| container.get("current_model_id"))
        .and_then(Value::as_str);
    let Some(arr) = container
        .get("availableModels")
        .or_else(|| container.get("available_models"))
        .or_else(|| container.as_array().map(|_| container))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };

    arr.iter()
        .filter_map(|item| {
            let id = item
                .get("modelId")
                .or_else(|| item.get("model_id"))
                .or_else(|| item.get("id"))
                .and_then(Value::as_str)?
                .to_owned();
            let display_name = item
                .get("name")
                .or_else(|| item.get("displayName"))
                .and_then(Value::as_str)
                .unwrap_or(&id)
                .to_owned();
            let description = item
                .get("description")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let is_default = current.is_some_and(|c| c == id);
            Some(ModelInfo {
                id,
                display_name,
                description,
                is_default,
                efforts: Vec::new(),
                default_effort: None,
            })
        })
        .collect()
}

pub(super) fn parse_acp_config_options(value: &Value) -> Vec<ConfigOption> {
    let Some(arr) = value
        .get("configOptions")
        .or_else(|| value.get("config_options"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };

    arr.iter()
        .filter_map(|item| {
            let id = item.get("id").and_then(Value::as_str)?.to_owned();
            let label = item
                .get("name")
                .or_else(|| item.get("label"))
                .and_then(Value::as_str)
                .unwrap_or(&id)
                .to_owned();
            let category = item
                .get("category")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let current_value = item
                .get("currentValue")
                .or_else(|| item.get("current_value"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();

            let mut choices = Vec::new();
            if let Some(opts) = item.get("options").and_then(Value::as_array) {
                for opt in opts {
                    // ACP configOptions can be flat options or grouped option sets.
                    if let Some(group_opts) = opt.get("options").and_then(Value::as_array) {
                        for nested in group_opts {
                            if let Some(choice) = parse_choice(nested) {
                                choices.push(choice);
                            }
                        }
                    } else if let Some(choice) = parse_choice(opt) {
                        choices.push(choice);
                    }
                }
            }

            Some(ConfigOption {
                id,
                category,
                label,
                current_value,
                choices,
            })
        })
        .collect()
}

fn parse_choice(val: &Value) -> Option<ConfigOptionChoice> {
    let value = val
        .get("value")
        .or_else(|| val.get("id"))
        .and_then(Value::as_str)?
        .to_owned();
    let label = val
        .get("name")
        .or_else(|| val.get("label"))
        .and_then(Value::as_str)
        .unwrap_or(&value)
        .to_owned();
    Some(ConfigOptionChoice { value, label })
}

pub(super) fn extract_models_from_config_options(options: &[ConfigOption]) -> Vec<ModelInfo> {
    let Some(model_opt) = options
        .iter()
        .find(|opt| opt.category.as_deref() == Some("model") || opt.id == "model")
    else {
        return Vec::new();
    };
    model_opt
        .choices
        .iter()
        .map(|choice| ModelInfo {
            id: choice.value.clone(),
            display_name: choice.label.clone(),
            description: None,
            is_default: choice.value == model_opt.current_value,
            efforts: Vec::new(),
            default_effort: None,
        })
        .collect()
}

pub(super) fn extract_usage_payload(val: &Value) -> Option<&Value> {
    val.get("usage")
        .or_else(|| val.get("tokenUsage"))
        .or_else(|| val.get("token_usage"))
        .or_else(|| val.get("_meta").and_then(|m| m.get("usage")))
        .or_else(|| val.get("_meta").and_then(|m| m.get("tokenUsage")))
}

pub(super) fn apply_acp_usage(
    val: &Value,
    usage: &mut UsageSnapshot,
    accumulate_turn: bool,
) -> bool {
    let mut changed = if let Some(cost) = val.get("cost")
        && let Some(amount) = cost.get("amount").and_then(Value::as_f64)
        && let Some(currency) = cost.get("currency").and_then(Value::as_str)
        && !currency.trim().is_empty()
    {
        usage.cost = Some(crate::UsageCost {
            amount,
            currency: currency.to_owned(),
        });
        true
    } else {
        false
    };
    let apply_counter = |target: &mut u64, keys: &[&str]| -> bool {
        let Some(num) = first_u64(val, keys) else {
            return false;
        };
        *target = if accumulate_turn {
            target.saturating_add(num)
        } else {
            num
        };
        true
    };
    changed |= apply_counter(
        &mut usage.input_tokens,
        &[
            "inputTokens",
            "input_tokens",
            "promptTokens",
            "prompt_tokens",
        ],
    );
    changed |= apply_counter(
        &mut usage.output_tokens,
        &[
            "outputTokens",
            "output_tokens",
            "completionTokens",
            "completion_tokens",
        ],
    );
    changed |= apply_counter(
        &mut usage.cached_input_tokens,
        &[
            "cachedInputTokens",
            "cached_input_tokens",
            "cachedReadTokens",
            "cached_read_tokens",
            "cacheReadInputTokens",
            "cache_read_input_tokens",
        ],
    );
    if let Some(used) = first_u64(val, &["used", "totalTokens", "total_tokens"]) {
        usage.context_used_tokens = Some(used);
        changed = true;
    }
    if let Some(limit) = first_u64(
        val,
        &[
            "contextWindow",
            "context_window",
            "size",
            "maxTokens",
            "max_tokens",
        ],
    ) {
        usage.context_window_tokens = Some(limit);
        changed = true;
    }
    changed
}

fn first_u64(val: &Value, keys: &[&str]) -> Option<u64> {
    keys.iter()
        .find_map(|key| val.get(*key).and_then(Value::as_u64))
}

#[cfg(test)]
mod tests;
