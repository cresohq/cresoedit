//! Cursor ACP plan approval (`cursor/create_plan`) and todo checklist (`cursor/update_todos`).

use serde_json::{Value, json};

use crate::{
    AgentEvent, AgentPlan, LocalSessionId, PlanDecision, PlanPhase, PlanTodo, PlanTodoStatus,
};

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
