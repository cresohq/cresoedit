//! One shared queue for everything the user has to approve.
//!
//! Permissions and plans wait in the same line, so the prompt shown last on screen is always the
//! one the next answer goes to.

use std::collections::VecDeque;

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

    fn id(&self) -> &str {
        match self {
            Self::Permission(request) => &request.request_id,
            Self::Plan(plan) => &plan.request_id,
        }
    }

    const fn question(&self) -> &'static str {
        match self {
            Self::Permission(_) => PERMISSION_QUESTION,
            Self::Plan(_) => PLAN_QUESTION,
        }
    }
}

/// What changed in the queue.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Synced {
    /// Another prompt is at the front now, or none.
    pub(crate) front: bool,
    /// Prompts went away that were not answered here.
    pub(crate) closed: bool,
    /// Prompts that wait behind the one at the front are new.
    pub(crate) queued: bool,
}

/// Pending prompts in arrival order; the front one is shown and receives the next answer.
#[derive(Debug, Default)]
pub(crate) struct PromptQueue {
    prompts: VecDeque<PendingPrompt>,
    /// Requests that were answered here.
    answered: Vec<String>,
}

impl PromptQueue {
    /// Takes over the requests that are `open` in the chat. The ones that wait keep their order.
    pub(crate) fn sync(&mut self, mut open: Vec<PendingPrompt>) -> Synced {
        let mut synced = Synced::default();
        let front = self.front().cloned();
        // What was answered here is over, also before the chat says so.
        let answered = std::mem::take(&mut self.answered);
        let is_answered = |prompt: &PendingPrompt| answered.iter().any(|id| id == prompt.id());
        self.prompts.retain(|waiting| {
            let stays = open.iter().any(|prompt| prompt.is_same_request(waiting));
            let answered = is_answered(waiting);
            synced.closed |= !stays && !answered;
            stays && !answered
        });
        self.answered = open
            .iter()
            .filter(|prompt| is_answered(prompt))
            .map(|prompt| prompt.id().to_owned())
            .collect();
        open.retain(|prompt| !is_answered(prompt));
        for prompt in open {
            if let Some(old) = self
                .prompts
                .iter_mut()
                .find(|old| old.is_same_request(&prompt))
            {
                *old = prompt;
            } else {
                synced.queued |= !self.prompts.is_empty();
                self.prompts.push_back(prompt);
            }
        }
        synced.front = match (self.front(), &front) {
            (Some(new), Some(old)) => !new.is_same_request(old),
            (new, old) => new.is_some() != old.is_some(),
        };
        synced
    }

    /// The user answered this request here.
    pub(crate) fn note_answer(&mut self, request_id: &str) {
        self.answered.push(request_id.to_owned());
    }

    /// The answer to this request did not arrive.
    pub(crate) fn forget_answer(&mut self, request_id: &str) {
        self.answered.retain(|id| id != request_id);
    }

    /// The prompt the next answer goes to.
    pub(crate) fn front(&self) -> Option<&PendingPrompt> {
        self.prompts.front()
    }

    /// All open prompts, the one at the front first.
    pub(crate) fn all(&self) -> impl Iterator<Item = &PendingPrompt> {
        self.prompts.iter()
    }

    /// Full text of the front prompt, if there is one.
    pub(crate) fn render_front(&self) -> Option<String> {
        self.front().map(|prompt| match prompt {
            PendingPrompt::Permission(request) => format_permission_prompt(request, self.waiting()),
            PendingPrompt::Plan(plan) => format_plan_prompt(plan, self.waiting()),
        })
    }

    /// That another request waits, with the question the next answer belongs to.
    pub(crate) fn render_queued(&self) -> String {
        let question = self.front().map_or("", PendingPrompt::question);
        format!(
            "\n[request queued] ({} waiting — answer the current prompt first)\n{question}",
            self.waiting()
        )
    }

    /// Number of prompts behind the front one.
    pub(crate) fn waiting(&self) -> usize {
        self.prompts.len().saturating_sub(1)
    }
}

#[cfg(test)]
mod tests;
