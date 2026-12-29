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
    let frame: Value = serde_json::from_str(include_str!(
        "../../fixtures/codex/file-change-completed.json"
    ))?;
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
    let frame: Value = serde_json::from_str(include_str!(
        "../../fixtures/codex/rate-limits-updated.json"
    ))?;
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
        let window = parse_single_rate_window(&serde_json::json!({ "usedPercent": input }), "5h");
        assert_eq!(
            window.map(|window| window.used_percent.to_bits()),
            Some(expected.to_bits())
        );
    }
    assert!(parse_single_rate_window(&serde_json::json!({ "usedPercent": "31" }), "5h").is_none());
}

#[test]
fn parses_multi_bucket_codex_rate_limits_and_spend_cap() {
    let payload = serde_json::json!({
        "rateLimitsByLimitId": {
            "gpt-5-pro": {
                "limitName": "GPT-5 Pro",
                "primary": { "usedPercent": 60, "windowDurationMins": 300, "resetsAt": 1_730_948_100 }
            },
            "codex": {
                "primary": { "usedPercent": 20, "windowDurationMins": 300, "resetsAt": 1_730_948_100 },
                "secondary": { "usedPercent": 45, "windowDurationMins": 10_080, "resetsAt": 1_731_552_900 },
                "individualLimit": { "used": 25.0, "limit": 100.0, "resetsAt": 1_733_011_200 }
            }
        }
    });
    let windows = parse_codex_rate_limits(&payload);
    assert_eq!(windows.len(), 4);
    assert_eq!(windows.first().map(|w| w.label.as_str()), Some("5h Window"));
    assert_eq!(windows.get(1).map(|w| w.label.as_str()), Some("7d Limit"));
    assert_eq!(
        windows.get(2).map(|w| w.label.as_str()),
        Some("GPT-5 Pro 5h")
    );
    assert_eq!(
        windows.get(3).map(|w| w.label.as_str()),
        Some("Spend Limit")
    );
    assert_eq!(windows.get(3).map(|w| w.used_percent), Some(25.0));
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

#[test]
fn shows_review_output_as_text_and_labels_review_and_compaction() -> Result<(), &'static str> {
    let item = |item: serde_json::Value| serde_json::json!({ "threadId": "thr-1", "item": item });
    let exited = item(serde_json::json!({
        "type": "exitedReviewMode", "id": "r", "review": "  No issues found.\n"
    }));
    let Some(AgentEvent::TextDelta { delta, .. }) = map_notification(3, "item/completed", &exited)
    else {
        return Err("expected review text");
    };
    assert_eq!(delta, "No issues found.");
    assert!(map_notification(3, "item/started", &exited).is_none());

    let summary =
        |value| parse_codex_tool_item(&item(value), true).map(|tool_call| tool_call.summary);
    assert_eq!(
        summary(serde_json::json!({ "type": "contextCompaction", "id": "c" })).as_deref(),
        Some("Compact conversation")
    );
    assert_eq!(
        summary(serde_json::json!({ "type": "enteredReviewMode", "id": "e", "review": "current changes" }))
            .as_deref(),
        Some("Review current changes")
    );
    Ok(())
}

#[test]
fn maps_mcp_elicitation_to_an_approval_prompt() {
    let params = serde_json::json!({
        "serverName": "word-tools",
        "message": "Allow the word-tools MCP server to run tool \"count_words\"?",
        "mode": "form",
        "requestedSchema": { "type": "object", "properties": {} }
    });
    let request = map_elicitation_request(String::from("7"), &params);
    assert_eq!(request.request_id, "7");
    assert!(request.title.contains("word-tools"));
    assert!(request.detail.contains("count_words"));
    let ids: Vec<_> = request
        .options
        .iter()
        .map(|o| o.option_id.as_str())
        .collect();
    assert_eq!(ids, ["accept", "decline", "cancel"]);
    assert_eq!(request.mcp_server.as_deref(), Some("word-tools"));
    assert!(!request.can_auto_approve(crate::ApprovalMode::Ask, None));
    assert!(!request.can_auto_approve(crate::ApprovalMode::Auto, None));

    let builtin = map_elicitation_request(
        String::from("8"),
        &serde_json::json!({
            "serverName": "cresoedit",
            "mode": "form",
            "message": "Allow cresoedit to run list_active_agents?",
        }),
    );
    assert!(builtin.is_builtin_cresoedit_mcp());
    assert!(!builtin.can_auto_approve(crate::ApprovalMode::Ask, None));
    assert!(builtin.can_auto_approve_with_builtin_mcp(crate::ApprovalMode::Ask, None, true));
    assert!(builtin.can_auto_approve_with_builtin_mcp(crate::ApprovalMode::Auto, None, true));

    for propose in [
        serde_json::json!({
            "serverName": "cresoedit",
            "mode": "form",
            "message": "Allow the cresoedit MCP server to run tool \"propose_changes\"?",
        }),
        serde_json::json!({
            "serverName": "cresoedit",
            "mode": "form",
            "message": "Allow?",
            "_meta": { "tool_name": "propose_changes" },
        }),
    ] {
        let request = map_elicitation_request(String::from("10"), &propose);
        assert!(!request.is_builtin_cresoedit_mcp(), "{propose}");
        assert!(!request.can_auto_approve_with_builtin_mcp(crate::ApprovalMode::Auto, None, true));
    }

    let url_elicitation = map_elicitation_request(
        String::from("9"),
        &serde_json::json!({
            "serverName": "cresoedit",
            "mode": "url",
            "message": "Open external URL?",
        }),
    );
    assert!(!url_elicitation.is_builtin_cresoedit_mcp());
    assert!(!url_elicitation.can_auto_approve_with_builtin_mcp(
        crate::ApprovalMode::Ask,
        None,
        true
    ));
}

#[test]
fn elicitation_answers_with_an_action_and_items_with_a_decision() {
    for (option, action) in [
        ("accept", "accept"),
        ("decline", "decline"),
        ("cancel", "cancel"),
        ("", "decline"),
    ] {
        assert_eq!(
            approval_response(true, option),
            serde_json::json!({ "action": action })
        );
    }
    assert_eq!(
        approval_response(false, "acceptForSession"),
        serde_json::json!({ "decision": "acceptForSession" })
    );
    assert_eq!(
        approval_response(false, ""),
        serde_json::json!({ "decision": "decline" })
    );
}

#[test]
fn maps_mcp_tool_call_with_server_arguments_and_result() -> Result<(), &'static str> {
    // Shaped after the app-server `mcpToolCall` thread item.
    let started = serde_json::json!({ "item": {
        "type": "mcpToolCall", "id": "mcp_1", "server": "github", "tool": "list_issues",
        "status": "inProgress", "arguments": { "repo": "cresohq/cresoedit", "state": "open" },
        "result": null, "error": null
    }});
    let mut call = parse_codex_tool_item(&started, false).ok_or("missing tool call")?;
    let mcp = call.mcp.clone().ok_or("missing MCP call")?;
    assert_eq!(
        (mcp.server.as_str(), mcp.tool.as_str()),
        ("github", "list_issues")
    );
    assert_eq!(
        mcp.arguments.as_deref(),
        Some(r#"{"repo":"cresohq/cresoedit","state":"open"}"#)
    );
    assert_eq!(call.output, None);
    assert_eq!(call.status, ToolCallStatus::Running);

    let completed = serde_json::json!({ "item": {
        "type": "mcpToolCall", "id": "mcp_1", "server": "github", "tool": "list_issues",
        "status": "completed", "arguments": { "repo": "cresohq/cresoedit", "state": "open" },
        "result": { "content": [{ "type": "text", "text": "#444 Show MCP tool calls" }] },
        "error": null
    }});
    call.merge_update(parse_codex_tool_item(&completed, true).ok_or("missing tool call")?);
    assert_eq!(call.status, ToolCallStatus::Completed);
    assert_eq!(call.output.as_deref(), Some("#444 Show MCP tool calls"));
    assert!(call.mcp.is_some_and(|mcp| mcp.arguments.is_some()));
    Ok(())
}

#[test]
fn failed_mcp_tool_call_shows_the_error() -> Result<(), &'static str> {
    let failed = serde_json::json!({ "item": {
        "type": "mcpToolCall", "id": "mcp_2", "server": "github", "tool": "get_issue",
        "status": "failed", "arguments": {}, "result": null,
        "error": { "message": "tool call failed: not found" }
    }});
    let call = parse_codex_tool_item(&failed, true).ok_or("missing tool call")?;
    assert_eq!(call.status, ToolCallStatus::Failed);
    assert_eq!(call.output.as_deref(), Some("tool call failed: not found"));
    assert_eq!(call.mcp.and_then(|mcp| mcp.arguments), None);
    Ok(())
}

#[test]
fn other_items_have_no_mcp_call() -> Result<(), &'static str> {
    let item = serde_json::json!({ "item": { "type": "commandExecution", "command": "ls" } });
    let call = parse_codex_tool_item(&item, false).ok_or("missing tool call")?;
    assert_eq!(call.mcp, None);
    Ok(())
}

#[test]
fn an_error_codex_recovers_from_does_not_fail_the_turn() {
    let error = |retries: bool| {
        let params = serde_json::json!({
            "error": { "message": "stream disconnected" }, "willRetry": retries,
            "threadId": "t", "turnId": "1"
        });
        map_notification(3, "error", &params)
    };
    assert!(error(true).is_none());
    assert!(
        matches!(error(false), Some(AgentEvent::Error { message, .. }) if message == "stream disconnected")
    );
}

#[test]
fn models_carry_the_efforts_the_server_lists_for_them() {
    let models = parse_codex_models(&serde_json::json!({ "data": [
        {
            "id": "gpt-big",
            "supportedReasoningEfforts": [
                { "reasoningEffort": "low", "description": "Fast" },
                { "reasoningEffort": "xhigh" },
                { "description": "no value" },
            ],
            "defaultReasoningEffort": "low",
        },
        { "id": "gpt-plain" },
    ]}));
    let efforts: Vec<Vec<(&str, &str)>> = models
        .iter()
        .map(|model| {
            let efforts = model.efforts.iter();
            efforts
                .map(|effort| (effort.value.as_str(), effort.label.as_str()))
                .collect()
        })
        .collect();
    assert_eq!(efforts, [vec![("low", "Low"), ("xhigh", "Xhigh")], vec![]]);
    let defaults: Vec<_> = models.iter().map(|m| m.default_effort.as_deref()).collect();
    assert_eq!(defaults, [Some("low"), None]);
}
