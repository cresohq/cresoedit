use std::path::PathBuf;

use crate::protocol::json_text::trimmed_text;
use num_traits::AsPrimitive as _;
use serde_json::{Value, json};
use tracing::debug;

use crate::protocol::{mcp_call, tool_output_preview};
use crate::{
    AgentEvent, ConfigOptionChoice, LocalSessionId, McpCall, ModelInfo, PermissionOption,
    PermissionOptionKind, PermissionRequest, ToolCallInfo, ToolCallStatus, UsageSnapshot,
    UsageWindow,
};

pub(super) fn map_notification(
    local_id: LocalSessionId,
    method: &str,
    params: &Value,
) -> Option<AgentEvent> {
    match method {
        "item/agentMessage/delta" | "agentMessage/delta" => Some(AgentEvent::TextDelta {
            local_id,
            delta: params.get("delta")?.as_str()?.to_owned(),
        }),
        "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" | "reasoning/delta" => {
            Some(AgentEvent::ThinkingDelta {
                local_id,
                delta: params.get("delta")?.as_str()?.to_owned(),
            })
        }
        "item/completed" if item_type(params) == Some("exitedReviewMode") => {
            let review = params.pointer("/item/review")?.as_str()?.trim();
            (!review.is_empty()).then(|| AgentEvent::TextDelta {
                local_id,
                delta: review.to_owned(),
            })
        }
        "item/started" | "item/completed" => Some(AgentEvent::ToolCallUpdated {
            local_id,
            tool_call: parse_codex_tool_item(params, method == "item/completed")?,
        }),
        "turn/completed" => {
            let stop_reason = params
                .get("turn")
                .and_then(|t| t.get("status"))
                .or_else(|| params.get("status"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            Some(AgentEvent::TurnCompleted {
                local_id,
                stop_reason,
            })
        }
        // Codex connects again by itself; the turn goes on.
        "error" if params.get("willRetry").and_then(Value::as_bool) == Some(true) => {
            debug!("Codex tries again after an error");
            None
        }
        "error" => {
            let msg = params
                .get("message")
                .or_else(|| params.get("error").and_then(|e| e.get("message")))
                .and_then(Value::as_str)
                .unwrap_or("Codex server error");
            Some(AgentEvent::Error {
                local_id,
                message: msg.to_owned(),
            })
        }
        _ => {
            debug!(method, "Ignoring unhandled Codex notification");
            None
        }
    }
}

pub(super) fn map_permission_request(
    request_id: String,
    method: &str,
    params: &Value,
) -> PermissionRequest {
    let command = params
        .get("command")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let reason = params
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let title = if method.contains("command") {
        String::from("Codex wants to run a command")
    } else if method.contains("file") {
        String::from("Codex wants to edit files")
    } else {
        format!("Codex approval: {method}")
    };
    let detail = command
        .as_deref()
        .filter(|c| !c.is_empty())
        .map_or_else(|| reason.to_owned(), ToOwned::to_owned);

    let available = params.get("availableDecisions").and_then(Value::as_array);
    let options = [
        ("accept", "Allow once", PermissionOptionKind::AllowOnce),
        (
            "acceptForSession",
            "Allow for session",
            PermissionOptionKind::AllowAlways,
        ),
        ("decline", "Deny", PermissionOptionKind::RejectOnce),
        ("cancel", "Cancel", PermissionOptionKind::RejectOnce),
    ]
    .into_iter()
    .filter(|(id, ..)| {
        available.map_or(*id != "cancel", |decisions| {
            decisions
                .iter()
                .any(|decision| decision.as_str() == Some(id))
        })
    })
    .map(|(id, label, kind)| PermissionOption {
        option_id: id.to_owned(),
        label: label.to_owned(),
        kind,
    })
    .collect();

    PermissionRequest {
        request_id,
        title,
        detail,
        tool_name: Some(method.to_owned()),
        command,
        file_path: params
            .get("path")
            .and_then(Value::as_str)
            .map(PathBuf::from),
        crosses_sandbox_boundary: true,
        mcp_server: None,
        options,
    }
}

/// Server request method Codex uses to ask before an MCP tool runs.
pub(super) const ELICITATION_METHOD: &str = "mcpServer/elicitation/request";

/// Approval prompt for an MCP elicitation request (Codex asks this way before an MCP tool runs).
pub(super) fn map_elicitation_request(request_id: String, params: &Value) -> PermissionRequest {
    let message = params
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let server = params.get("serverName").and_then(Value::as_str);
    let elicitation_mode = params.get("mode").and_then(Value::as_str);
    // `propose_changes` changes CresoEdit's setup: it always asks like any other MCP tool.
    let is_builtin_tool_elicitation = server == Some(crate::creso_mcp::CRESOEDIT_MCP_SERVER_KEY)
        && !matches!(elicitation_mode, Some("url"))
        && !names_propose_tool(params);
    let title = server.map_or_else(
        || String::from("Codex wants to call an MCP tool"),
        |name| format!("Codex wants to call an MCP tool of {name}"),
    );
    let option = |id: &str, label: &str, kind| PermissionOption {
        option_id: id.to_owned(),
        label: label.to_owned(),
        kind,
    };
    PermissionRequest {
        request_id,
        title,
        detail: message.to_owned(),
        tool_name: Some(ELICITATION_METHOD.to_owned()),
        command: None,
        file_path: None,
        crosses_sandbox_boundary: !is_builtin_tool_elicitation,
        mcp_server: if is_builtin_tool_elicitation {
            Some(String::from(crate::creso_mcp::CRESOEDIT_MCP_SERVER_KEY))
        } else {
            server
                .filter(|name| *name != crate::creso_mcp::CRESOEDIT_MCP_SERVER_KEY)
                .map(ToOwned::to_owned)
        },
        options: vec![
            option("accept", "Allow once", PermissionOptionKind::AllowOnce),
            option("decline", "Deny", PermissionOptionKind::RejectOnce),
            option("cancel", "Cancel", PermissionOptionKind::RejectOnce),
        ],
    }
}

/// Whether an elicitation asks about `propose_changes`: its tool name in `_meta`, or the tool
/// named in the message Codex writes (`… run tool "propose_changes"?`).
fn names_propose_tool(params: &Value) -> bool {
    let meta_tool = [
        "/_meta/tool_name",
        "/_meta/toolName",
        "/_meta/tool",
        "/toolName",
        "/tool",
    ]
    .iter()
    .filter_map(|pointer| params.pointer(pointer).and_then(Value::as_str))
    .any(crate::creso_mcp::is_propose_tool_name);
    let message = params
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default();
    meta_tool || message.contains(crate::creso_mcp::setup::TOOL_PROPOSE_CHANGES)
}

/// Response to a pending Codex approval: elicitations answer `action`, the others `decision`.
pub(super) fn approval_response(elicitation: bool, option_id: &str) -> Value {
    if elicitation {
        let action = match option_id {
            "accept" | "acceptForSession" => "accept",
            "cancel" => "cancel",
            _ => "decline",
        };
        json!({ "action": action })
    } else {
        let decision = if option_id.is_empty() {
            "decline"
        } else {
            option_id
        };
        json!({ "decision": decision })
    }
}

pub(super) fn thread_name(value: &Value) -> Option<&str> {
    trimmed_text(value, "name").or_else(|| trimmed_text(value, "title"))
}

pub(super) fn parse_codex_models(val: &Value) -> Vec<ModelInfo> {
    let Some(arr) = val
        .get("data")
        .or_else(|| val.get("models"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let id = item
                .get("id")
                .or_else(|| item.get("model"))
                .and_then(Value::as_str)?
                .to_owned();
            let display_name = item
                .get("displayName")
                .or_else(|| item.get("display_name"))
                .or_else(|| item.get("name"))
                .and_then(Value::as_str)
                .unwrap_or(&id)
                .to_owned();
            let description = item
                .get("description")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let is_default = item
                .get("isDefault")
                .or_else(|| item.get("is_default"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Some(ModelInfo {
                id,
                display_name,
                description,
                is_default,
                efforts: codex_model_efforts(item),
                default_effort: trimmed_text(item, "defaultReasoningEffort").map(ToOwned::to_owned),
            })
        })
        .collect()
}

/// The reasoning efforts `model/list` reports for one model, in its order.
fn codex_model_efforts(model: &Value) -> Vec<ConfigOptionChoice> {
    let efforts = model.get("supportedReasoningEfforts");
    efforts
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|effort| trimmed_text(effort, "reasoningEffort"))
        .map(|value| ConfigOptionChoice {
            value: value.to_owned(),
            label: capitalized(value),
        })
        .collect()
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_default(|first| {
        let mut label: String = first.to_uppercase().collect();
        label.push_str(chars.as_str());
        label
    })
}

pub(super) fn parse_codex_account(val: &Value, usage: &mut UsageSnapshot) -> Option<String> {
    let acct = val.get("account").unwrap_or(val);
    let email = acct.get("email").and_then(Value::as_str);
    let plan = acct
        .get("planType")
        .or_else(|| acct.get("plan_type"))
        .or_else(|| acct.get("plan"))
        .and_then(Value::as_str);
    usage.plan_label = plan.map(ToOwned::to_owned);
    match (email, plan) {
        (Some(e), Some(p)) => Some(format!("{e} ({p})")),
        (Some(e), None) => Some(e.to_owned()),
        (None, Some(p)) => Some(format!("ChatGPT {p}")),
        (None, None) => None,
    }
}

pub(super) fn parse_codex_rate_limits(val: &Value) -> Vec<UsageWindow> {
    let mut windows = Vec::new();
    let buckets = codex_rate_limit_buckets(val);
    let bucket_count = buckets.len();
    for (limit_id, bucket) in &buckets {
        let general = *limit_id == "codex"
            || (bucket_count == 1
                && bucket
                    .get("limitName")
                    .or_else(|| bucket.get("limit_name"))
                    .and_then(Value::as_str)
                    .is_none_or(|name| name.trim().is_empty()));
        let scope_name = bucket
            .get("limitName")
            .or_else(|| bucket.get("limit_name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(limit_id);
        for (key, fallback_label) in [("primary", "5h Window"), ("secondary", "7d Limit")] {
            if let Some(win) = bucket.get(key)
                && let Some(mut parsed) = parse_single_rate_window(win, fallback_label)
            {
                if !general {
                    parsed.label = format!("{scope_name} {}", parsed.short_label());
                }
                windows.push(parsed);
            }
        }
    }
    if let Some(spend) = parse_codex_individual_spend_limit(&buckets, val) {
        windows.push(spend);
    }
    windows
}

fn codex_rate_limit_buckets(val: &Value) -> Vec<(&str, &Value)> {
    if let Some(map) = val
        .get("rateLimitsByLimitId")
        .or_else(|| val.get("rate_limits_by_limit_id"))
        .and_then(Value::as_object)
    {
        let mut entries: Vec<(&str, &Value)> = map
            .iter()
            .filter(|(_, bucket)| bucket.is_object())
            .map(|(id, bucket)| (id.as_str(), bucket))
            .collect();
        if !entries.is_empty() {
            entries.sort_by_key(|(id, _)| (*id != "codex", *id));
            return entries;
        }
    }
    let root = val
        .get("rateLimits")
        .or_else(|| val.get("rate_limits"))
        .unwrap_or(val);
    if root.is_object() {
        vec![("codex", root)]
    } else {
        Vec::new()
    }
}

fn parse_codex_individual_spend_limit(
    buckets: &[(&str, &Value)],
    val: &Value,
) -> Option<UsageWindow> {
    let legacy = val.get("rateLimits").or_else(|| val.get("rate_limits"));
    let snapshot = buckets
        .iter()
        .map(|(_, bucket)| *bucket)
        .chain(legacy)
        .find_map(|bucket| {
            bucket
                .get("individualLimit")
                .or_else(|| bucket.get("individual_limit"))
                .filter(|item| item.is_object())
        })?;
    let cap = snapshot
        .get("limit")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite() && *value > 0.0);
    let used = snapshot
        .get("used")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite() && *value >= 0.0);
    let used_percent: f32 = if let (Some(used), Some(cap)) = (used, cap) {
        ((used / cap) * 100.0).clamp(0.0, 100.0).as_()
    } else {
        let remaining = snapshot
            .get("remainingPercent")
            .or_else(|| snapshot.get("remaining_percent"))
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite())?;
        (100.0 - remaining).clamp(0.0, 100.0).as_()
    };
    let reset_at = snapshot
        .get("resetsAt")
        .or_else(|| snapshot.get("resets_at"))
        .map(|v| v.as_str().map_or_else(|| v.to_string(), ToOwned::to_owned));
    Some(UsageWindow {
        label: String::from("Spend Limit"),
        used_percent,
        reset_at,
    })
}

fn parse_single_rate_window(win: &Value, fallback_label: &str) -> Option<UsageWindow> {
    let used_percent = win
        .get("usedPercent")
        .or_else(|| win.get("used_percent"))
        .and_then(Value::as_f64)
        .map(|value| value.clamp(0.0, 100.0).as_())?;
    let label = win
        .get("windowDurationMins")
        .or_else(|| win.get("window_duration_mins"))
        .and_then(Value::as_u64)
        .map_or_else(
            || fallback_label.to_owned(),
            |mins| {
                if mins >= 1440 {
                    format!("{}d Limit", mins / 1440)
                } else if mins >= 60 {
                    format!("{}h Window", mins / 60)
                } else {
                    format!("{mins}m Window")
                }
            },
        );
    let reset_at = win
        .get("resetsAt")
        .or_else(|| win.get("resets_at"))
        .map(|v| v.as_str().map_or_else(|| v.to_string(), ToOwned::to_owned));
    Some(UsageWindow {
        label,
        used_percent,
        reset_at,
    })
}

pub(super) fn apply_codex_token_usage(params: &Value, usage: &mut UsageSnapshot) {
    let info = params
        .get("tokenUsage")
        .or_else(|| params.get("token_usage"))
        .unwrap_or(params);
    let totals = info.get("total").unwrap_or(info);
    if let Some(input) = totals
        .get("inputTokens")
        .or_else(|| totals.get("input_tokens"))
        .and_then(Value::as_u64)
    {
        usage.input_tokens = input;
    }
    if let Some(output) = totals
        .get("outputTokens")
        .or_else(|| totals.get("output_tokens"))
        .and_then(Value::as_u64)
    {
        usage.output_tokens = output;
    }
    if let Some(cached) = totals
        .get("cachedInputTokens")
        .or_else(|| totals.get("cached_input_tokens"))
        .and_then(Value::as_u64)
    {
        usage.cached_input_tokens = cached;
    }
    if let Some(ctx) = info
        .get("modelContextWindow")
        .or_else(|| info.get("model_context_window"))
        .and_then(Value::as_u64)
    {
        usage.context_window_tokens = Some(ctx);
    }
}

fn item_type(params: &Value) -> Option<&str> {
    params.pointer("/item/type")?.as_str()
}

fn parse_codex_tool_item(params: &Value, completed: bool) -> Option<ToolCallInfo> {
    let item = params.get("item")?;
    let item_type = item.get("type").and_then(Value::as_str)?;
    if matches!(
        item_type,
        "agentMessage" | "userMessage" | "reasoning" | "exitedReviewMode"
    ) {
        return None;
    }
    let call_id = item
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("item")
        .to_owned();
    let status = if completed {
        let failed = item
            .get("status")
            .and_then(Value::as_str)
            .is_some_and(|s| s == "failed" || s == "declined");
        if failed {
            ToolCallStatus::Failed
        } else {
            ToolCallStatus::Completed
        }
    } else {
        ToolCallStatus::Running
    };

    let summary = match item_type {
        "contextCompaction" => String::from("Compact conversation"),
        "enteredReviewMode" => item.get("review").and_then(Value::as_str).map_or_else(
            || String::from("Review"),
            |target| format!("Review {target}"),
        ),
        _ => item
            .get("command")
            .or_else(|| item.get("tool"))
            .or_else(|| item.get("query"))
            .and_then(Value::as_str)
            .unwrap_or(item_type)
            .to_owned(),
    };

    let mut touched_files = Vec::new();
    if let Some(changes) = item.get("changes").and_then(Value::as_array) {
        for change in changes {
            if let Some(path) = change.get("path").and_then(Value::as_str) {
                touched_files.push(PathBuf::from(path));
            }
        }
    }

    let mcp = (item_type == "mcpToolCall").then(|| codex_mcp_call(item));
    let output = if mcp.is_some() {
        codex_mcp_output(item, status)
    } else {
        item.get("aggregatedOutput")
            .or_else(|| item.get("output"))
            .and_then(Value::as_str)
            .map(tool_output_preview)
    };

    Some(ToolCallInfo {
        call_id,
        name: item_type.to_owned(),
        summary,
        output,
        status,
        touched_files,
        subagent: None,
        parent_call_id: None,
        mcp,
    })
}

/// Server, tool, and arguments of a Codex `mcpToolCall` item.
fn codex_mcp_call(item: &Value) -> McpCall {
    let text = |key| {
        item.get(key)
            .and_then(Value::as_str)
            .map_or_else(String::new, |text| text.trim().to_owned())
    };
    McpCall {
        server: text("server"),
        tool: text("tool"),
        arguments: item.get("arguments").and_then(mcp_call::arguments_text),
        result: None,
    }
}

/// Result text of a Codex `mcpToolCall` item, or the error message when it failed.
fn codex_mcp_output(item: &Value, status: ToolCallStatus) -> Option<String> {
    let error = item.get("error").and_then(mcp_call::error_message);
    let result = item
        .get("result")
        .filter(|result| !result.is_null())
        .map(mcp_call::result_preview)
        .filter(|text| !text.trim().is_empty());
    if status == ToolCallStatus::Failed {
        error.or(result)
    } else {
        result.or(error)
    }
}

#[cfg(test)]
mod tests;
