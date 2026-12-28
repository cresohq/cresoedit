//! One shared queue for everything the user has to approve.
//!
//! Permissions and plans wait in the same line, so the prompt shown last on screen is always the
//! one the next answer goes to.

use std::collections::VecDeque;

use creso_agents::delegation::routed_child;
use creso_agents::{AgentPlan, PermissionRequest};

use crate::permissions::{
    PERMISSION_QUESTION, PLAN_QUESTION, format_permission_prompt, format_plan_prompt,
};

/// A request from the agent that waits for an explicit user decision.
#[derive(Debug, Clone)]
pub(crate) enum PendingPrompt {
    /// Permission to run a tool or command.
    Permission(PermissionRequest),
    /// Approval of a proposed plan.
    Plan(AgentPlan),
}

impl PendingPrompt {
    fn is_same_request(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Permission(a), Self::Permission(b)) => a.request_id == b.request_id,
            (Self::Plan(a), Self::Plan(b)) => a.request_id == b.request_id,
            _ => false,
        }
    }

    const fn is_plan(&self) -> bool {
        matches!(self, Self::Plan(_))
    }

    fn is_from_subagent(&self) -> bool {
        matches!(self, Self::Permission(request) if routed_child(&request.request_id).is_some())
    }

    const fn question(&self) -> &'static str {
        match self {
            Self::Permission(_) => PERMISSION_QUESTION,
            Self::Plan(_) => PLAN_QUESTION,
        }
    }
}

/// Pending prompts in arrival order; the front one is shown and receives the next answer.
#[derive(Debug, Default)]
pub(crate) struct PromptQueue {
    prompts: VecDeque<PendingPrompt>,
}

impl PromptQueue {
    /// Adds `prompt` at the end, or replaces the waiting prompt with the same request ID.
    ///
    /// Returns the text to print: the full prompt when it is at the front, otherwise a notice
    /// that repeats the question the next answer belongs to.
    pub(crate) fn enqueue(&mut self, prompt: PendingPrompt) -> String {
        let position = self
            .prompts
            .iter()
            .position(|waiting| waiting.is_same_request(&prompt));
        if let Some(waiting) = position.and_then(|index| self.prompts.get_mut(index)) {
            *waiting = prompt;
        } else {
            self.prompts.push_back(prompt);
        }
        if position == Some(0) || self.prompts.len() == 1 {
            return self.render_front().unwrap_or_default();
        }
        let question = self.front().map_or("", PendingPrompt::question);
        format!(
            "\n[request queued] ({} waiting — answer the current prompt first)\n{question}",
            self.waiting()
        )
    }

    /// The prompt the next answer goes to.
    pub(crate) fn front(&self) -> Option<&PendingPrompt> {
        self.prompts.front()
    }

    /// Removes the front prompt, which makes the next one current.
    pub(crate) fn pop(&mut self) -> Option<PendingPrompt> {
        self.prompts.pop_front()
    }

    /// Full text of the front prompt, if there is one.
    pub(crate) fn render_front(&self) -> Option<String> {
        self.front().map(|prompt| match prompt {
            PendingPrompt::Permission(request) => format_permission_prompt(request, self.waiting()),
            PendingPrompt::Plan(plan) => format_plan_prompt(plan, self.waiting()),
        })
    }

    /// Drops all prompts and returns whether there were any.
    pub(crate) fn clear(&mut self) -> bool {
        let had_prompts = !self.prompts.is_empty();
        self.prompts.clear();
        had_prompts
    }

    /// Drops the permissions, which end with their turn, and returns whether there were any.
    ///
    /// Plans stay: Cursor ends its turn while a plan still waits for approval. Requests of
    /// background subagents stay too, they outlive the turn that started them.
    pub(crate) fn clear_permissions(&mut self) -> bool {
        let before = self.prompts.len();
        self.prompts
            .retain(|prompt| prompt.is_plan() || prompt.is_from_subagent());
        self.prompts.len() != before
    }

    /// Whether the permission request `request_id` waits here.
    pub(crate) fn has_permission(&self, request_id: &str) -> bool {
        self.prompts.iter().any(|prompt| {
            matches!(prompt, PendingPrompt::Permission(request) if request.request_id == request_id)
        })
    }

    /// Drops every subagent request except `keep`. Returns whether that removed the front prompt.
    pub(crate) fn keep_subagent_request(&mut self, keep: Option<&str>) -> bool {
        let stale = |prompt: &PendingPrompt| {
            prompt.is_from_subagent()
                && !matches!(
                    prompt,
                    PendingPrompt::Permission(request) if Some(request.request_id.as_str()) == keep
                )
        };
        let front_removed = self.front().is_some_and(stale);
        self.prompts.retain(|prompt| !stale(prompt));
        front_removed
    }

    /// Number of prompts behind the front one.
    pub(crate) fn waiting(&self) -> usize {
        self.prompts.len().saturating_sub(1)
    }
}

#[cfg(test)]
mod tests;
