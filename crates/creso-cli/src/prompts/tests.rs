use creso_agents::{AgentPlan, PermissionRequest, PlanDecision};

use super::{PendingPrompt, PromptQueue};

fn permission(id: &str, title: &str) -> PendingPrompt {
    PendingPrompt::Permission(PermissionRequest {
        request_id: String::from(id),
        title: String::from(title),
        detail: String::new(),
        tool_name: None,
        command: None,
        file_path: None,
        crosses_sandbox_boundary: false,
        mcp_server: None,
        options: Vec::new(),
    })
}

fn plan(id: &str, name: &str) -> PendingPrompt {
    PendingPrompt::Plan(AgentPlan {
        request_id: String::from(id),
        tool_call_id: String::new(),
        name: Some(String::from(name)),
        overview: None,
        plan_markdown: String::new(),
        todos: Vec::new(),
        phases: Vec::new(),
        decision: PlanDecision::Pending,
    })
}

#[test]
fn queued_plan_repeats_the_question_of_the_open_permission() {
    let mut queue = PromptQueue::default();
    assert!(
        queue
            .enqueue(permission("p1", "Delete files"))
            .contains("Delete files")
    );

    let notice = queue.enqueue(plan("plan-1", "Refactor"));
    assert!(notice.contains("[request queued] (1 waiting"));
    assert!(!notice.contains("Accept plan?"));
    assert!(notice.ends_with("Choose option number or 'n' to deny (default: deny): "));
}

#[test]
fn prompts_leave_in_arrival_order_across_kinds() {
    let mut queue = PromptQueue::default();
    queue.enqueue(plan("same-id", "First plan"));
    queue.enqueue(permission("same-id", "Command"));
    queue.enqueue(plan("plan-2", "Second plan"));

    for expected in ["First plan", "Command", "Second plan"] {
        assert!(
            queue
                .render_front()
                .is_some_and(|text| text.contains(expected))
        );
        assert!(queue.pop().is_some());
    }
    assert!(queue.pop().is_none());
    assert!(!queue.clear());
}

#[test]
fn repeated_request_updates_in_place() {
    let mut queue = PromptQueue::default();
    queue.enqueue(permission("p1", "First"));
    queue.enqueue(permission("p2", "Second"));
    queue.enqueue(permission("p2", "Second updated"));
    assert!(
        queue
            .enqueue(permission("p1", "First updated"))
            .contains("First updated (1 more queued)")
    );

    queue.pop();
    assert!(
        queue
            .render_front()
            .is_some_and(|text| text.contains("Second updated"))
    );
    assert!(queue.clear());
}
