use std::path::PathBuf;

use serde_json::{Value, json};

use crate::protocol::{tool_output_preview, truncate_preview};
use crate::{
    AgentEvent, AgentPlan, ConfigOption, ConfigOptionChoice, LocalSessionId, ModelInfo,
    PermissionOption, PermissionOptionKind, PermissionRequest, PlanDecision, PlanPhase, PlanTodo,
    PlanTodoStatus, ProviderId, SessionSummary, ToolCallInfo, ToolCallStatus, UsageSnapshot,
    clamp_chat_title,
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

pub(super) fn cursor_todos_event(local_id: LocalSessionId, params: &Value) -> AgentEvent {
    let todos = parse_plan_todos(params.get("todos"));
    let merge = params
        .get("merge")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    AgentEvent::TodosUpdated {
        local_id,
        todos,
        merge,
    }
}

fn acp_update_kind(update: &Value) -> &str {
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

pub(super) fn map_permission_request(request_id: String, params: &Value) -> PermissionRequest {
    let tool = params.get("toolCall").or_else(|| params.get("tool_call"));
    let title = tool
        .and_then(|t| t.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("Agent requests permission")
        .to_owned();
    let tool_name = tool
        .and_then(|t| t.get("kind").or_else(|| t.get("name")))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let detail = tool
        .and_then(|t| t.get("rawInput").or_else(|| t.get("raw_input")))
        .map_or_default(|v| v.as_str().map_or_else(|| v.to_string(), ToOwned::to_owned));

    let mut options = Vec::new();
    if let Some(arr) = params.get("options").and_then(Value::as_array) {
        for item in arr {
            let option_id = item
                .get("optionId")
                .or_else(|| item.get("option_id"))
                .or_else(|| item.get("id"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let label = item
                .get("name")
                .or_else(|| item.get("label"))
                .and_then(Value::as_str)
                .unwrap_or(&option_id)
                .to_owned();
            let kind_str = item
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("allow_once");
            let kind = match kind_str {
                "allow_always" | "allow-always" => PermissionOptionKind::AllowAlways,
                "reject_once" | "reject-once" => PermissionOptionKind::RejectOnce,
                "reject_always" | "reject-always" => PermissionOptionKind::RejectAlways,
                _ => PermissionOptionKind::AllowOnce,
            };
            if !option_id.is_empty() {
                options.push(PermissionOption {
                    option_id,
                    label,
                    kind,
                });
            }
        }
    }
    if options.is_empty() {
        options = vec![
            PermissionOption {
                option_id: String::from("allow-once"),
                label: String::from("Allow once"),
                kind: PermissionOptionKind::AllowOnce,
            },
            PermissionOption {
                option_id: String::from("allow-always"),
                label: String::from("Always allow"),
                kind: PermissionOptionKind::AllowAlways,
            },
            PermissionOption {
                option_id: String::from("reject-once"),
                label: String::from("Deny"),
                kind: PermissionOptionKind::RejectOnce,
            },
        ];
    }
    PermissionRequest {
        request_id,
        title,
        detail,
        tool_name,
        command: None,
        file_path: None,
        crosses_sandbox_boundary: false,
        options,
    }
}

/// Nested `{ outcome: { outcome } }` envelope required by Cursor ACP.
/// A flat `{ outcome: "accepted" }` is treated as cancellation by the agent.
pub(super) fn cursor_create_plan_result(accepted: bool, reason: Option<String>) -> Value {
    if accepted {
        json!({ "outcome": { "outcome": "accepted" } })
    } else if let Some(reason) = reason.filter(|r| !r.trim().is_empty()) {
        json!({ "outcome": { "outcome": "rejected", "reason": reason } })
    } else {
        json!({ "outcome": { "outcome": "rejected" } })
    }
}

pub(super) fn parse_cursor_create_plan(request_id: String, params: &Value) -> AgentPlan {
    let tool_call_id = params
        .get("toolCallId")
        .or_else(|| params.get("tool_call_id"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let overview = params
        .get("overview")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let plan_markdown = params
        .get("plan")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let todos = parse_plan_todos(params.get("todos"));
    let mut phases = Vec::new();
    if let Some(arr) = params.get("phases").and_then(Value::as_array) {
        for phase in arr {
            let phase_name = phase
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Phase")
                .to_owned();
            phases.push(PlanPhase {
                name: phase_name,
                todos: parse_plan_todos(phase.get("todos")),
            });
        }
    }
    let is_project = params
        .get("isProject")
        .or_else(|| params.get("is_project"))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    AgentPlan {
        request_id,
        tool_call_id,
        name,
        overview,
        plan_markdown,
        todos,
        phases,
        is_project,
        decision: PlanDecision::Pending,
    }
}

pub(super) fn parse_plan_todos(value: Option<&Value>) -> Vec<PlanTodo> {
    let Some(arr) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut todos = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .map_or_else(|| format!("todo-{idx}"), ToOwned::to_owned);
        let content = item
            .get("content")
            .or_else(|| item.get("text"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if content.trim().is_empty() {
            continue;
        }
        let status = item
            .get("status")
            .and_then(Value::as_str)
            .map_or(PlanTodoStatus::Pending, PlanTodoStatus::parse);
        todos.push(PlanTodo {
            id,
            content,
            status,
        });
    }
    todos
}

pub(super) fn todos_to_json(todos: &[PlanTodo]) -> Vec<Value> {
    todos
        .iter()
        .map(|todo| {
            json!({
                "id": todo.id,
                "content": todo.content,
                "status": match todo.status {
                    PlanTodoStatus::Pending => "pending",
                    PlanTodoStatus::InProgress => "in_progress",
                    PlanTodoStatus::Completed => "completed",
                    PlanTodoStatus::Cancelled => "cancelled",
                }
            })
        })
        .collect()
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

    let status = match update
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("in_progress")
    {
        "pending" => ToolCallStatus::Pending,
        "completed" | "done" | "success" => ToolCallStatus::Completed,
        "failed" | "error" | "rejected" => ToolCallStatus::Failed,
        _ => ToolCallStatus::Running,
    };

    let output = update
        .get("rawOutput")
        .or_else(|| update.get("raw_output"))
        .map(|val| {
            val.as_str().map_or_else(
                || tool_output_preview(&val.to_string()),
                tool_output_preview,
            )
        });

    ToolCallInfo {
        call_id,
        name,
        summary,
        output,
        status,
        touched_files,
    }
}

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
        })
        .collect()
}

pub(super) fn parse_acp_session_list(
    val: &Value,
    provider: ProviderId,
    profile_id: Option<&str>,
) -> Vec<SessionSummary> {
    let Some(arr) = val
        .get("sessions")
        .or_else(|| val.get("data"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let session_id = item
                .get("sessionId")
                .or_else(|| item.get("session_id"))
                .or_else(|| item.get("id"))
                .and_then(Value::as_str)?
                .to_owned();
            let title = acp_title(item).unwrap_or("Untitled chat").to_owned();
            let cwd = item.get("cwd").and_then(Value::as_str).map(PathBuf::from);
            let updated_at = item
                .get("updatedAt")
                .or_else(|| item.get("updated_at"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            Some(SessionSummary {
                session_id,
                provider,
                profile_id: profile_id.map(ToOwned::to_owned),
                title,
                cwd,
                updated_at,
            })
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
    let mut changed = false;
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
mod tests {
    use super::*;

    #[test]
    fn maps_documented_tool_call() -> Result<(), Box<dyn std::error::Error>> {
        // https://agentclientprotocol.com/protocol/v1/tool-calls#creating
        let frame: Value = serde_json::from_str(include_str!("../fixtures/acp/tool-call.json"))?;
        assert_eq!(
            frame.get("method").and_then(Value::as_str),
            Some("session/update")
        );
        let params = frame.get("params").ok_or("missing notification params")?;
        let Some(AgentEvent::ToolCallUpdated {
            local_id,
            tool_call,
        }) = map_session_update(7, "sess_abc123def456", params)
        else {
            return Err("expected a tool call event".into());
        };
        assert_eq!(local_id, 7);
        assert_eq!(tool_call.call_id, "call_001");
        assert_eq!(tool_call.name, "Read");
        assert_eq!(tool_call.summary, "Reading configuration file");
        assert_eq!(tool_call.status, ToolCallStatus::Pending);
        Ok(())
    }

    #[test]
    fn maps_documented_permission_options() -> Result<(), Box<dyn std::error::Error>> {
        // https://agentclientprotocol.com/protocol/v1/tool-calls#requesting-permission
        let frame: Value =
            serde_json::from_str(include_str!("../fixtures/acp/request-permission.json"))?;
        let request_id = frame.get("id").ok_or("missing request id")?.to_string();
        let params = frame.get("params").ok_or("missing request params")?;
        let request = map_permission_request(request_id, params);
        assert_eq!(request.request_id, "5");
        assert_eq!(request.title, "Agent requests permission");
        assert_eq!(
            request
                .options
                .iter()
                .map(|option| (option.option_id.as_str(), option.kind))
                .collect::<Vec<_>>(),
            [
                ("allow-once", PermissionOptionKind::AllowOnce),
                ("reject-once", PermissionOptionKind::RejectOnce)
            ]
        );
        Ok(())
    }

    #[test]
    fn maps_titles_only_for_the_matching_session() {
        let params = json!({
            "sessionId": "chat-1",
            "update": { "sessionUpdate": "session_info_update", "title": " Fix parser " }
        });
        assert!(map_session_update(7, "chat-2", &params).is_none());
        assert!(matches!(
            map_session_update(7, "chat-1", &params),
            Some(AgentEvent::TitleUpdated { local_id: 7, remote_session_id, title })
                if remote_session_id == "chat-1" && title == "Fix parser"
        ));

        let long = "t".repeat(crate::MAX_CHAT_TITLE_CHARS + 20);
        let long_params = json!({
            "sessionId": "chat-1",
            "update": { "sessionUpdate": "session_info_update", "title": long }
        });
        assert!(matches!(
            map_session_update(7, "chat-1", &long_params),
            Some(AgentEvent::TitleUpdated { title, .. })
                if title.chars().count() == crate::MAX_CHAT_TITLE_CHARS
                    && title == "t".repeat(crate::MAX_CHAT_TITLE_CHARS)
        ));
    }

    #[test]
    fn parses_cursor_create_plan_payload() {
        let params = json!({
            "toolCallId": "call_124",
            "name": "Refactor tabs",
            "overview": "Tighten layout behavior.",
            "plan": "1. Inspect\n2. Update",
            "todos": [
                { "id": "todo-1", "content": "Inspect", "status": "completed" },
                { "id": "todo-2", "content": "Update", "status": "pending" }
            ],
            "isProject": false
        });
        let plan = parse_cursor_create_plan(String::from("42"), &params);
        assert_eq!(plan.request_id, "42");
        assert_eq!(plan.tool_call_id, "call_124");
        assert_eq!(plan.name.as_deref(), Some("Refactor tabs"));
        assert_eq!(plan.todos.len(), 2);
        assert_eq!(
            plan.todos.first().map(|t| t.status),
            Some(PlanTodoStatus::Completed)
        );
        assert_eq!(plan.decision, PlanDecision::Pending);
        assert_ne!(plan.plan_markdown, "");
    }

    #[test]
    fn create_plan_result_uses_nested_outcome_envelope() {
        assert_eq!(
            cursor_create_plan_result(true, None),
            json!({ "outcome": { "outcome": "accepted" } })
        );
        assert_eq!(
            cursor_create_plan_result(false, None),
            json!({ "outcome": { "outcome": "rejected" } })
        );
        assert_eq!(
            cursor_create_plan_result(false, Some(String::from("not that"))),
            json!({ "outcome": { "outcome": "rejected", "reason": "not that" } })
        );
    }

    #[test]
    fn extracts_acp_diff_content_paths_as_edits() {
        let update = json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call_diff_1",
            "status": "completed",
            "content": [
                {
                    "type": "diff",
                    "path": "/project/src/app.rs",
                    "oldText": "fn a() {}",
                    "newText": "fn b() {}"
                }
            ]
        });
        let call = parse_acp_tool_call(&update);
        assert_eq!(call.name, "Edit");
        assert!(call.is_file_edit());
        assert_eq!(
            call.touched_files,
            vec![PathBuf::from("/project/src/app.rs")]
        );
    }
}
