//! What is new in a transcript since it was looked at last, in the order it is shown.

use std::fmt::Write as _;
use std::sync::Arc;

use creso_agents::{
    AgentPlan, ChatMessage, ChatMessageRole, PlanDecision, ToolCallInfo, ToolCallStatus,
};

/// Something new in a transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Delta {
    /// The transcript is not a continuation of what was shown: it follows from the beginning.
    StartOver,
    User(String),
    /// A note of the chat itself.
    Note(String),
    /// More thinking or text of the answer being written.
    Thinking(String),
    Text(String),
    /// A tool call that is new, or its new label or status.
    Tool {
        call_id: String,
        label: String,
        status: ToolCallStatus,
    },
}

/// What was shown of a message.
#[derive(Debug)]
struct Seen {
    role: ChatMessageRole,
    /// The text of a message that is complete at once.
    text: Option<String>,
    text_len: usize,
    thinking_len: usize,
    tools: Vec<(String, ToolCallStatus)>,
    decision: Option<PlanDecision>,
}

/// Remembers how much of a transcript was shown.
#[derive(Debug, Default)]
pub(crate) struct Feed {
    seen: Vec<Seen>,
}

impl Feed {
    /// What is new in `messages`.
    pub(crate) fn follow(&mut self, messages: &[Arc<ChatMessage>]) -> Vec<Delta> {
        let mut new = Vec::new();
        let mut pairs = self.seen.iter().zip(messages);
        if self.seen.len() > messages.len()
            || !pairs.all(|(seen, message)| seen.goes_on_with(message))
        {
            self.seen.clear();
            new.push(Delta::StartOver);
        }
        for (seen, message) in self.seen.iter_mut().zip(messages) {
            seen.follow(message, &mut new);
        }
        for message in messages.iter().skip(self.seen.len()) {
            let mut seen = Seen {
                role: message.role,
                text: None,
                text_len: 0,
                thinking_len: 0,
                tools: Vec::new(),
                decision: None,
            };
            seen.follow(message, &mut new);
            self.seen.push(seen);
        }
        new
    }
}

impl Seen {
    /// Whether `message` is the one that was shown, maybe with more in it. A message that got
    /// another id while the manager started again is the same.
    fn goes_on_with(&self, message: &ChatMessage) -> bool {
        if self.role != message.role {
            return false;
        }
        if self.role != ChatMessageRole::Assistant {
            return self.text.as_ref() == Some(&message.text);
        }
        message.text.is_char_boundary(self.text_len)
            && message.thinking.is_char_boundary(self.thinking_len)
            && self.tools.len() <= message.tool_calls.len()
    }

    fn follow(&mut self, message: &ChatMessage, new: &mut Vec<Delta>) {
        if message.role != ChatMessageRole::Assistant {
            if self.text.is_none() {
                self.text = Some(message.text.clone());
                new.push(if message.role == ChatMessageRole::User {
                    Delta::User(user_text(message))
                } else {
                    Delta::Note(message.text.clone())
                });
            }
            return;
        }
        // The order inside an answer is not told. One that is complete shows what led to its
        // text first; while it is written, text comes before the tools the agent uses after it.
        let is_whole = !message.is_streaming && self.text_len == 0;
        let thinking = message.thinking.get(self.thinking_len..);
        if let Some(thinking) = thinking.filter(|thinking| !thinking.is_empty()) {
            new.push(Delta::Thinking(thinking.to_owned()));
            self.thinking_len = message.thinking.len();
        }
        if is_whole {
            self.follow_tools(&message.tool_calls, new);
        }
        let text = message.text.get(self.text_len..);
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            new.push(Delta::Text(text.to_owned()));
            self.text_len = message.text.len();
        }
        if !is_whole {
            self.follow_tools(&message.tool_calls, new);
        }
        if let Some(plan) = &message.plan
            && self.decision != Some(plan.decision)
        {
            self.decision = Some(plan.decision);
            new.extend(plan_note(plan).map(Delta::Note));
        }
    }

    fn follow_tools(&mut self, calls: &[ToolCallInfo], new: &mut Vec<Delta>) {
        for (place, call) in calls.iter().enumerate() {
            let label = [call.summary.trim(), call.name.trim()]
                .into_iter()
                .find(|label| !label.is_empty())
                .unwrap_or_default();
            match self.tools.get_mut(place) {
                Some((known, status)) if known == label && *status == call.status => continue,
                Some(known) => *known = (label.to_owned(), call.status),
                None => self.tools.push((label.to_owned(), call.status)),
            }
            new.push(Delta::Tool {
                call_id: call.call_id.clone(),
                label: label.to_owned(),
                status: call.status,
            });
        }
    }
}

/// The text of a message, and what is attached to it without a place in the text.
fn user_text(message: &ChatMessage) -> String {
    let mut text = message.text.clone();
    let chips = message.context_chips.iter();
    for chip in chips.filter(|chip| chip.inline_range.is_none()) {
        let _ = write!(text, "\n[{}]", chip.label);
    }
    text
}

/// What became of a plan. One that waits is shown as a question.
fn plan_note(plan: &AgentPlan) -> Option<String> {
    let outcome = match plan.decision {
        PlanDecision::Pending => return None,
        PlanDecision::Accepted => "Plan accepted",
        PlanDecision::Rejected => "Plan rejected",
        PlanDecision::Cancelled => "Plan cancelled",
        PlanDecision::Informational => "Plan",
    };
    let mut note = String::from(outcome);
    if let Some(name) = plan.name.as_deref().filter(|name| !name.trim().is_empty()) {
        let _ = write!(note, ": {}", name.trim());
    }
    let body = plan.plan_markdown.trim();
    if !body.is_empty() {
        let _ = write!(note, "\n{body}");
    }
    Some(note)
}

#[cfg(test)]
mod tests;
