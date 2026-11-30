use std::path::PathBuf;

use num_traits::AsPrimitive as _;
use serde_json::Value;
use tracing::debug;

use crate::protocol::tool_output_preview;
use crate::{
    AgentEvent, LocalSessionId, ModelInfo, PermissionOption, PermissionOptionKind,
    PermissionRequest, ProviderId, SessionSummary, ToolCallInfo, ToolCallStatus, UsageSnapshot,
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
        options,
    }
}

pub(super) fn name_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(super) fn thread_name(value: &Value) -> Option<&str> {
    name_field(value, "name").or_else(|| name_field(value, "title"))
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
            })
        })
        .collect()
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
    let root = val
        .get("rateLimits")
        .or_else(|| val.get("rate_limits"))
        .unwrap_or(val);
    let mut windows = Vec::new();
    for (key, fallback_label) in [("primary", "5h Window"), ("secondary", "7d Limit")] {
        if let Some(win) = root.get(key)
            && let Some(parsed) = parse_single_rate_window(win, fallback_label)
        {
            windows.push(parsed);
        }
    }
    windows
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

pub(super) fn parse_codex_threads(val: &Value, profile_id: Option<&str>) -> Vec<SessionSummary> {
    let Some(arr) = val
        .get("data")
        .or_else(|| val.get("threads"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let session_id = item.get("id").and_then(Value::as_str)?.to_owned();
            let title = thread_name(item)
                .or_else(|| name_field(item, "preview"))
                .unwrap_or("Codex thread")
                .to_owned();
            let cwd = item.get("cwd").and_then(Value::as_str).map(PathBuf::from);
            let updated_at = item
                .get("updatedAt")
                .or_else(|| item.get("updated_at"))
                .map(|v| v.as_str().map_or_else(|| v.to_string(), ToOwned::to_owned));
            Some(SessionSummary {
                session_id,
                provider: ProviderId::Codex,
                profile_id: profile_id.map(ToOwned::to_owned),
                title,
                cwd,
                updated_at,
            })
        })
        .collect()
}

fn parse_codex_tool_item(params: &Value, completed: bool) -> Option<ToolCallInfo> {
    let item = params.get("item")?;
    let item_type = item.get("type").and_then(Value::as_str)?;
    if matches!(item_type, "agentMessage" | "userMessage" | "reasoning") {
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

    let summary = item
        .get("command")
        .or_else(|| item.get("tool"))
        .or_else(|| item.get("query"))
        .and_then(Value::as_str)
        .unwrap_or(item_type)
        .to_owned();

    let mut touched_files = Vec::new();
    if let Some(changes) = item.get("changes").and_then(Value::as_array) {
        for change in changes {
            if let Some(path) = change.get("path").and_then(Value::as_str) {
                touched_files.push(PathBuf::from(path));
            }
        }
    }

    let output = item
        .get("aggregatedOutput")
        .or_else(|| item.get("output"))
        .and_then(Value::as_str)
        .map(tool_output_preview);

    Some(ToolCallInfo {
        call_id,
        name: item_type.to_owned(),
        summary,
        output,
        status,
        touched_files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_output_uses_a_bounded_unicode_preview() -> Result<(), &'static str> {
        let prefix = "🦀".repeat(600);
        let mut item = serde_json::json!({
            "item": { "type": "commandExecution", "aggregatedOutput": format!("{prefix}more") }
        });
        let parsed = parse_codex_tool_item(&item, true).ok_or("missing tool call")?;
        assert_eq!(parsed.output, Some(format!("{prefix}…")));

        item.pointer_mut("/item/aggregatedOutput")
            .ok_or("missing fixture output")?
            .clone_from(&Value::String(prefix.clone()));
        let parsed = parse_codex_tool_item(&item, true).ok_or("missing tool call")?;
        assert_eq!(parsed.output, Some(prefix));
        Ok(())
    }

    #[test]
    fn maps_failed_file_change_and_preserves_the_path() -> Result<(), Box<dyn std::error::Error>> {
        // File change notification shaped after https://learn.chatgpt.com/docs/app-server#items
        let frame: Value =
            serde_json::from_str(include_str!("../fixtures/codex/file-change-completed.json"))?;
        let method = frame
            .get("method")
            .and_then(Value::as_str)
            .ok_or("missing method")?;
        let params = frame.get("params").ok_or("missing notification params")?;
        let Some(AgentEvent::ToolCallUpdated {
            local_id,
            tool_call,
        }) = map_notification(3, method, params)
        else {
            return Err("expected a tool call event".into());
        };
        assert_eq!(local_id, 3);
        assert_eq!(tool_call.call_id, "item_789");
        assert_eq!(tool_call.name, "fileChange");
        assert_eq!(tool_call.status, ToolCallStatus::Failed);
        assert_eq!(
            tool_call.touched_files,
            [PathBuf::from("/home/user/project/README.md")]
        );
        assert!(matches!(
            map_notification(3, "item/started", params),
            Some(AgentEvent::ToolCallUpdated { tool_call, .. }) if tool_call.status == ToolCallStatus::Running
        ));
        Ok(())
    }

    #[test]
    fn maps_documented_rate_limit_notification() -> Result<(), Box<dyn std::error::Error>> {
        // https://learn.chatgpt.com/docs/app-server#6-rate-limits-chatgpt
        let frame: Value =
            serde_json::from_str(include_str!("../fixtures/codex/rate-limits-updated.json"))?;
        let params = frame.get("params").ok_or("missing notification params")?;
        let windows = parse_codex_rate_limits(params);
        let [window] = windows.as_slice() else {
            return Err("expected one quota window".into());
        };
        assert_eq!(window.label, "15m Window");
        assert_eq!(window.used_percent.to_bits(), 31.0_f32.to_bits());
        assert_eq!(window.reset_at.as_deref(), Some("1730948100"));
        Ok(())
    }

    #[test]
    fn rate_limits_clamp_before_narrowing_and_keep_fractional_percentages() {
        for (input, expected) in [(-1e100, 0.0_f32), (31.25, 31.25), (1e100, 100.0)] {
            let window =
                parse_single_rate_window(&serde_json::json!({ "usedPercent": input }), "5h");
            assert_eq!(
                window.map(|window| window.used_percent.to_bits()),
                Some(expected.to_bits())
            );
        }
        assert!(
            parse_single_rate_window(&serde_json::json!({ "usedPercent": "31" }), "5h").is_none()
        );
    }

    #[test]
    fn maps_command_approval_details_and_decisions() {
        let params = serde_json::json!({
            "itemId": "item_789",
            "threadId": "thr_123",
            "turnId": "turn_456",
            "command": "git status --short",
            "reason": "Show the current changes"
        });
        let request = map_permission_request(
            String::from("5"),
            "item/commandExecution/requestApproval",
            &params,
        );
        assert_eq!(request.request_id, "5");
        assert!(request.crosses_sandbox_boundary);
        assert_eq!(request.command.as_deref(), Some("git status --short"));
        assert_eq!(request.detail, "git status --short");
        assert_eq!(
            request
                .options
                .iter()
                .map(|option| (option.option_id.as_str(), option.kind))
                .collect::<Vec<_>>(),
            [
                ("accept", PermissionOptionKind::AllowOnce),
                ("acceptForSession", PermissionOptionKind::AllowAlways),
                ("decline", PermissionOptionKind::RejectOnce),
            ]
        );
    }
    #[test]
    fn offers_only_decisions_supported_by_the_command_approval_request() {
        let request = map_permission_request(
            String::from("git-approval"),
            "item/commandExecution/requestApproval",
            &serde_json::json!({
                "command": "git add src/lib.rs",
                "availableDecisions": ["accept", "cancel"]
            }),
        );

        assert_eq!(
            request
                .options
                .iter()
                .map(|option| option.option_id.as_str())
                .collect::<Vec<_>>(),
            ["accept", "cancel"]
        );
    }
}
