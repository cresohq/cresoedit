use serde::{Deserialize, Serialize};

/// Lifecycle status of a single step inside an [`AgentPlan`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanTodoStatus {
    /// Not started yet.
    Pending,
    /// Currently being worked on.
    InProgress,
    /// Finished successfully.
    Completed,
    /// Explicitly cancelled / skipped.
    Cancelled,
}

impl PlanTodoStatus {
    /// Parses Cursor ACP todo status strings (`pending`, `in_progress`, …).
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "in_progress" | "in-progress" | "running" => Self::InProgress,
            "completed" | "done" | "success" => Self::Completed,
            "cancelled" | "canceled" | "skipped" => Self::Cancelled,
            _ => Self::Pending,
        }
    }

    /// Short label for the plan card checklist.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Pending => "Pending",
            Self::InProgress => "In progress",
            Self::Completed => "Done",
            Self::Cancelled => "Cancelled",
        }
    }
}

/// One actionable step inside a Cursor/ACP plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanTodo {
    /// Stable todo identifier from the agent.
    pub id: String,
    /// Human-readable step description.
    pub content: String,
    /// Current progress status.
    pub status: PlanTodoStatus,
}

/// Named group of todos for larger multi-phase plans.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanPhase {
    /// Phase headline.
    pub name: String,
    /// Todos belonging to this phase.
    pub todos: Vec<PlanTodo>,
}

/// User decision state for a plan approval request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanDecision {
    /// Waiting for the user to accept or reject.
    Pending,
    /// User accepted — agent may continue executing.
    Accepted,
    /// User rejected the plan.
    Rejected,
    /// Request was cancelled (session closed / superseded).
    Cancelled,
    /// Progress checklist announced without an approval request.
    Informational,
}

/// Structured plan or progress checklist shown in the chat UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPlan {
    /// Opaque JSON-RPC correlation ID used to answer the blocking create-plan request.
    pub request_id: String,
    /// Provider tool-call id when supplied.
    pub tool_call_id: String,
    /// Optional short plan title.
    pub name: Option<String>,
    /// Optional one-line overview.
    pub overview: Option<String>,
    /// Full markdown plan body.
    pub plan_markdown: String,
    /// Flat todo list (also used when phases are absent).
    pub todos: Vec<PlanTodo>,
    /// Optional phase groupings for larger plans.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phases: Vec<PlanPhase>,
    /// Whether the agent marked this as a project-level plan.
    #[serde(default)]
    pub is_project: bool,
    /// Current accept/reject state.
    pub decision: PlanDecision,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_todo_status_parses_cursor_variants() {
        assert_eq!(PlanTodoStatus::parse("pending"), PlanTodoStatus::Pending);
        assert_eq!(
            PlanTodoStatus::parse("in_progress"),
            PlanTodoStatus::InProgress
        );
        assert_eq!(
            PlanTodoStatus::parse("completed"),
            PlanTodoStatus::Completed
        );
        assert_eq!(
            PlanTodoStatus::parse("cancelled"),
            PlanTodoStatus::Cancelled
        );
    }
}
