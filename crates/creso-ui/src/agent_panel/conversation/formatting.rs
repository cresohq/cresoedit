use creso_agents::{AgentPlan, ToolCallInfo, ToolCallStatus};

/// Label for the agent-chat account chip: prefer a set profile name over the email hint.
pub(super) fn chat_profile_chip_label(profile_label: &str, account_hint: Option<&str>) -> String {
    let label = profile_label.trim();
    if label.is_empty() {
        account_hint
            .map(str::trim)
            .filter(|hint| !hint.is_empty())
            .unwrap_or("Account")
            .to_owned()
    } else {
        label.to_owned()
    }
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
        format!("{attachment_count} attachment(s)")
    } else {
        format!("{truncated} (+{attachment_count} ctx)")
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

pub(super) fn describe_tool_call(tc: &ToolCallInfo) -> String {
    let name = tc.name.trim();
    let summary = tc.summary.trim();
    if is_command_execution(name) {
        return command_text(summary).unwrap_or("Command").to_owned();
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
            .map_or_else(|| String::from("Step"), |f| format!("File: {f}")),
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

pub(super) fn tool_call_detail(tc: &ToolCallInfo) -> Option<(&'static str, &str)> {
    let name = tc.name.trim();
    let summary = tc.summary.trim();
    if is_command_execution(name) {
        command_text(summary).map(|command| ("Command", command))
    } else {
        (!summary.is_empty() && !summary.eq_ignore_ascii_case(name)).then_some(("Details", summary))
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

/// Short status for a group of tools. Failures stay visible while the group is active.
pub(super) fn summarize_tool_calls(calls: &[ToolCallInfo]) -> (String, ToolCallStatus) {
    let (active, failed) = calls
        .iter()
        .fold((0, 0), |(active, failed), call| match call.status {
            ToolCallStatus::Pending | ToolCallStatus::Running => (active + 1, failed),
            ToolCallStatus::Failed => (active, failed + 1),
            ToolCallStatus::Completed => (active, failed),
        });
    match (active, failed) {
        (0, 0) => (String::from("Done"), ToolCallStatus::Completed),
        (0, failed) => (format!("{failed} failed"), ToolCallStatus::Failed),
        (active, 0) => (format!("{active} active"), ToolCallStatus::Running),
        (active, failed) => (
            format!("{failed} failed · {active} active"),
            ToolCallStatus::Failed,
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{
        USER_MESSAGE_COLLAPSE_MAX_CHARS, USER_MESSAGE_COLLAPSE_MAX_LINES, chat_profile_chip_label,
        describe_tool_call, format_queue_preview, plan_step_count, summarize_tool_calls,
        tool_call_detail, tool_call_preview, truncate_plan_overview, user_message_is_collapsible,
    };
    use creso_agents::{
        AgentPlan, PlanDecision, PlanPhase, PlanTodo, PlanTodoStatus, ToolCallInfo, ToolCallStatus,
    };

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
            is_project: false,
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
        };
        let mut calls = vec![
            call(ToolCallStatus::Completed),
            call(ToolCallStatus::Running),
            call(ToolCallStatus::Pending),
        ];
        assert_eq!(
            summarize_tool_calls(&calls),
            (String::from("2 active"), ToolCallStatus::Running),
        );
        calls.push(call(ToolCallStatus::Failed));
        assert_eq!(
            summarize_tool_calls(&calls),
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
            summarize_tool_calls(&calls),
            (String::from("1 failed"), ToolCallStatus::Failed),
        );
        calls.pop();
        assert_eq!(
            summarize_tool_calls(&calls),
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
        };
        assert_eq!(describe_tool_call(&tool), "Read Cargo.toml");
        tool.summary = String::from("Cargo.toml");
        assert_eq!(describe_tool_call(&tool), "Read: Cargo.toml");
        tool.name.clear();
        tool.summary.clear();
        assert_eq!(describe_tool_call(&tool), "File: Cargo.toml");
        tool.touched_files.clear();
        assert_eq!(describe_tool_call(&tool), "Step");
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
        };
        assert_eq!(describe_tool_call(&tool), "cargo check");
        assert_eq!(tool_call_detail(&tool), Some(("Command", "cargo check")));
        tool.name = String::from("Command Execution");
        tool.summary = String::from("Command Execution: cargo check\n cargo test");
        assert_eq!(describe_tool_call(&tool), "cargo check\n cargo test");
        assert_eq!(
            tool_call_detail(&tool),
            Some(("Command", "cargo check\n cargo test"))
        );

        tool.summary = String::from("command_execution");
        assert_eq!(describe_tool_call(&tool), "Command");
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
}
