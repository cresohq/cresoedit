use std::path::PathBuf;

use super::{
    USER_MESSAGE_COLLAPSE_MAX_CHARS, USER_MESSAGE_COLLAPSE_MAX_LINES, active_subagents_heading,
    chat_profile_chip_label, describe_tool_call, format_queue_preview, plan_step_count,
    subagent_activity, subagent_heading, summarize_tool_calls, tool_call_count, tool_call_detail,
    tool_call_output_label, tool_call_preview, truncate_plan_overview, user_message_is_collapsible,
};
use creso_agents::{
    AgentPlan, McpCall, PlanDecision, PlanPhase, PlanTodo, PlanTodoStatus, SubagentInfo,
    ToolCallInfo, ToolCallStatus, split_tool_calls,
};

mod mcp;

#[test]
fn prefers_profile_name_over_email_in_chat_chip() {
    assert_eq!(
        chat_profile_chip_label("Work", Some("dev@example.com")),
        "Work"
    );
    assert_eq!(
        chat_profile_chip_label("  Personal  ", Some("a@b.c")),
        "Personal"
    );
    assert_eq!(
        chat_profile_chip_label("", Some("dev@example.com")),
        "dev@example.com"
    );
    assert_eq!(chat_profile_chip_label("   ", None), "Account");
}

#[test]
fn formats_queued_text_and_context_for_narrow_previews() {
    assert_eq!(
        format_queue_preview("  fix\n  the bug ", 2),
        "fix the bug (+2 ctx)"
    );
    assert_eq!(format_queue_preview(" \n ", 1), "1 attachment(s)");
    assert_eq!(format_queue_preview("", 0), "");
    let limit = "文".repeat(90);
    assert_eq!(format_queue_preview(&limit, 0), limit);
    assert_eq!(
        format_queue_preview(&format!("{limit}x"), 0),
        format!("{limit}…")
    );
}

#[test]
fn truncates_plan_overviews_at_character_boundaries() {
    let limit = "é".repeat(120);
    assert_eq!(truncate_plan_overview(&limit), limit);
    assert_eq!(
        truncate_plan_overview(&format!("{limit}x")),
        format!("{limit}…")
    );
}

#[test]
fn collapses_own_prompts_past_line_or_character_budget() {
    assert!(!user_message_is_collapsible("short prompt"));
    assert!(!user_message_is_collapsible("a\nb\nc\nd\ne"));
    assert!(user_message_is_collapsible("a\nb\nc\nd\ne\nf"));
    let under_chars = "文".repeat(USER_MESSAGE_COLLAPSE_MAX_CHARS);
    assert!(!user_message_is_collapsible(&under_chars));
    assert!(user_message_is_collapsible(&format!("{under_chars}x")));
    assert!(!user_message_is_collapsible(""));
    let within_lines = (0..USER_MESSAGE_COLLAPSE_MAX_LINES)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!user_message_is_collapsible(&within_lines));
}

#[test]
fn counts_plan_steps_once_when_todos_are_grouped() {
    let todo = PlanTodo {
        id: String::from("review"),
        content: String::from("Review the changes"),
        status: PlanTodoStatus::Pending,
    };
    let mut plan = AgentPlan {
        request_id: String::new(),
        tool_call_id: String::new(),
        name: None,
        overview: None,
        plan_markdown: String::new(),
        todos: vec![todo.clone()],
        phases: Vec::new(),
        decision: PlanDecision::Informational,
    };
    assert_eq!(plan_step_count(&plan), 1);
    plan.phases = vec![
        PlanPhase {
            name: String::from("First"),
            todos: vec![todo.clone()],
        },
        PlanPhase {
            name: String::from("Second"),
            todos: vec![todo],
        },
    ];
    assert_eq!(plan_step_count(&plan), 2);
}

#[test]
fn tool_group_status_keeps_failures_visible_during_live_progress() {
    let call = |status| ToolCallInfo {
        call_id: String::new(),
        name: String::new(),
        summary: String::new(),
        output: None,
        status,
        touched_files: Vec::new(),
        subagent: None,
        parent_call_id: None,
        mcp: None,
    };
    let mut calls = vec![
        call(ToolCallStatus::Completed),
        call(ToolCallStatus::Running),
        call(ToolCallStatus::Pending),
    ];
    assert_eq!(
        summarize_tool_calls(&split_tool_calls(&calls).calls),
        (String::from("2 active"), ToolCallStatus::Running),
    );
    calls.push(call(ToolCallStatus::Failed));
    assert_eq!(
        summarize_tool_calls(&split_tool_calls(&calls).calls),
        (String::from("1 failed · 2 active"), ToolCallStatus::Failed),
    );
    for call in &mut calls {
        if matches!(
            call.status,
            ToolCallStatus::Pending | ToolCallStatus::Running
        ) {
            call.status = ToolCallStatus::Completed;
        }
    }
    assert_eq!(
        summarize_tool_calls(&split_tool_calls(&calls).calls),
        (String::from("1 failed"), ToolCallStatus::Failed),
    );
    calls.pop();
    assert_eq!(
        summarize_tool_calls(&split_tool_calls(&calls).calls),
        (String::from("Done"), ToolCallStatus::Completed),
    );
}

#[test]
fn avoids_repeated_tool_names_and_falls_back_to_the_changed_file() {
    let mut tool = ToolCallInfo {
        call_id: String::new(),
        name: String::from(" Read "),
        summary: String::from(" Read Cargo.toml "),
        output: None,
        status: ToolCallStatus::Completed,
        touched_files: vec![PathBuf::from("crates/creso-ui/Cargo.toml")],
        subagent: None,
        parent_call_id: None,
        mcp: None,
    };
    assert_eq!(describe_tool_call(&tool, &[]), "Read Cargo.toml");
    tool.summary = String::from("Cargo.toml");
    assert_eq!(describe_tool_call(&tool, &[]), "Read: Cargo.toml");
    tool.name.clear();
    tool.summary.clear();
    assert_eq!(describe_tool_call(&tool, &[]), "File: Cargo.toml");
    tool.touched_files.clear();
    assert_eq!(describe_tool_call(&tool, &[]), "Step");
}

#[test]
fn command_rows_use_the_command_without_a_generic_prefix() {
    let mut tool = ToolCallInfo {
        call_id: String::new(),
        name: String::from("commandExecution"),
        summary: String::from("cargo check"),
        output: None,
        status: ToolCallStatus::Running,
        touched_files: Vec::new(),
        subagent: None,
        parent_call_id: None,
        mcp: None,
    };
    assert_eq!(describe_tool_call(&tool, &[]), "cargo check");
    assert_eq!(tool_call_detail(&tool), Some(("Command", "cargo check")));
    tool.name = String::from("Command Execution");
    tool.summary = String::from("Command Execution: cargo check\n cargo test");
    assert_eq!(describe_tool_call(&tool, &[]), "cargo check\n cargo test");
    assert_eq!(
        tool_call_detail(&tool),
        Some(("Command", "cargo check\n cargo test"))
    );

    tool.summary = String::from("command_execution");
    assert_eq!(describe_tool_call(&tool, &[]), "Command");
    assert_eq!(tool_call_detail(&tool), None);
}

#[test]
fn tool_previews_fit_one_line_and_truncate_at_character_boundaries() {
    assert_eq!(tool_call_preview("cargo check\ncargo test"), "cargo check…");
    let limit = "🦀".repeat(240);
    assert_eq!(tool_call_preview(&limit), limit);
    assert_eq!(
        tool_call_preview(&format!("{limit}🦀")),
        format!("{limit}…")
    );
}

fn launch(summary: &str, label: &str, task: &str) -> ToolCallInfo {
    ToolCallInfo {
        call_id: String::from("launch"),
        name: String::from("think"),
        summary: summary.to_owned(),
        output: None,
        status: ToolCallStatus::Running,
        touched_files: Vec::new(),
        subagent: Some(SubagentInfo {
            label: label.to_owned(),
            task: task.to_owned(),
            ..SubagentInfo::default()
        }),
        parent_call_id: None,
        mcp: None,
    }
}

#[test]
fn subagent_heading_names_the_agent_and_its_task() {
    assert_eq!(
        subagent_heading(&launch("Task", "Explore", "Find the parser")),
        (
            String::from("Subagent · Explore"),
            Some(String::from("Find the parser"))
        )
    );
    // Falls back to the call's title, but not to a title that only names the tool.
    assert_eq!(
        subagent_heading(&launch("Count files in cwd", "", "")).1,
        Some(String::from("Count files in cwd"))
    );
    assert_eq!(subagent_heading(&launch("spawn_subagent", "", "")).1, None);
    assert_eq!(
        subagent_heading(&launch("Count files", "", "agent")).1,
        Some(String::from("Count files"))
    );
    assert_eq!(
        subagent_heading(&launch("Explore", "Explore", "")),
        (String::from("Subagent · Explore"), None)
    );
}

#[test]
fn tool_call_count_uses_singular_for_one() {
    assert_eq!(tool_call_count(1), "1 tool call");
    assert_eq!(tool_call_count(0), "0 tool calls");
    assert_eq!(tool_call_count(4), "4 tool calls");
}

fn mcp_call(server: &str, tool: &str, status: ToolCallStatus) -> ToolCallInfo {
    ToolCallInfo {
        call_id: format!("{server}-{tool}"),
        summary: format!("mcp__{server}__{tool}: hint"),
        status,
        mcp: Some(McpCall {
            server: server.to_owned(),
            tool: tool.to_owned(),
            arguments: Some(String::from(r#"{"repo":"a/b"}"#)),
            result: None,
        }),
        ..ToolCallInfo::default()
    }
}

#[test]
fn mcp_calls_show_server_and_tool_without_a_details_panel() {
    let call = mcp_call("github", "list_issues", ToolCallStatus::Completed);
    assert_eq!(describe_tool_call(&call, &[]), "GitHub · list issues");
    let known = [(String::from("acme_tracker"), String::from("Acme Tracker"))];
    let call = mcp_call("acme_tracker", "getTicket", ToolCallStatus::Running);
    assert_eq!(
        describe_tool_call(&call, &known),
        "Acme Tracker · get ticket"
    );
    assert_eq!(tool_call_detail(&call), None);
}

#[test]
fn mcp_output_is_labeled_result_or_error() {
    let done = mcp_call("github", "get_issue", ToolCallStatus::Completed);
    let failed = mcp_call("github", "get_issue", ToolCallStatus::Failed);
    let plain = ToolCallInfo {
        status: ToolCallStatus::Failed,
        ..ToolCallInfo::default()
    };
    assert_eq!(tool_call_output_label(&done), "Result");
    assert_eq!(tool_call_output_label(&failed), "Error");
    assert_eq!(tool_call_output_label(&plain), "Output");
}

#[test]
fn tool_group_summary_leaves_out_subagents_and_their_calls() {
    let plain = |id: &str, status| ToolCallInfo {
        call_id: id.to_owned(),
        status,
        ..ToolCallInfo::default()
    };
    let calls = vec![
        plain("a", ToolCallStatus::Completed),
        ToolCallInfo {
            subagent: Some(SubagentInfo::default()),
            ..plain("s", ToolCallStatus::Running)
        },
        ToolCallInfo {
            parent_call_id: Some(String::from("s")),
            ..plain("c", ToolCallStatus::Failed)
        },
        plain("b", ToolCallStatus::Completed),
    ];
    let split = split_tool_calls(&calls);
    assert_eq!(split.calls.len(), 2);
    assert_eq!(
        summarize_tool_calls(&split.calls),
        (String::from("Done"), ToolCallStatus::Completed),
    );
}

#[test]
fn subagent_activity_shows_the_latest_call() {
    let calls = vec![
        launch("Task", "Explore", "Find the parser"),
        ToolCallInfo {
            call_id: String::from("c1"),
            name: String::from("Read"),
            summary: String::from("Read Cargo.toml"),
            parent_call_id: Some(String::from("launch")),
            ..ToolCallInfo::default()
        },
        ToolCallInfo {
            call_id: String::from("c2"),
            name: String::from("Grep"),
            summary: String::from("parser\nsecond line"),
            parent_call_id: Some(String::from("launch")),
            ..ToolCallInfo::default()
        },
    ];
    let split = split_tool_calls(&calls);
    let block = split.subagents.first();
    assert_eq!(
        block.and_then(|block| subagent_activity(block, &[])),
        Some(String::from("Grep: parser…"))
    );
    let idle = split_tool_calls(calls.get(..1).unwrap_or(&[]));
    assert_eq!(
        idle.subagents
            .first()
            .and_then(|block| subagent_activity(block, &[])),
        None
    );
}

#[test]
fn active_subagents_heading_counts_them() {
    assert_eq!(active_subagents_heading(1), "Subagent running");
    assert_eq!(active_subagents_heading(3), "3 subagents running");
}
