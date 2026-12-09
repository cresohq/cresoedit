//! Subagents: tool calls that hand work to another agent, and the calls that agent makes.
//!
//! A launch is a [`ToolCallInfo`] with [`ToolCallInfo::subagent`] set. Calls made inside the
//! subagent name the launch in [`ToolCallInfo::parent_call_id`]. [`group_tool_calls`] nests them
//! for display.

use serde::{Deserialize, Serialize};

use super::{ToolCallInfo, ToolCallStatus};

/// End state of a subagent, when the provider reports one apart from the launch call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubagentState {
    /// The subagent is working.
    Running,
    /// The subagent finished its task.
    Completed,
    /// The subagent ended with an error.
    Failed,
    /// The subagent was stopped or interrupted.
    Stopped,
}

/// What a launch tool call tells about its subagent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubagentInfo {
    /// Agent name, role, or type (`"Explore"`, `"general-purpose"`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Short task description.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub task: String,
    /// Full prompt the subagent got.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// The subagent's final answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    /// State reported by the provider. `None` when only the launch call's status is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<SubagentState>,
}

impl SubagentInfo {
    /// Takes the non-empty fields of a later partial update.
    pub fn merge(&mut self, incoming: Self) {
        if !incoming.label.is_empty() {
            self.label = incoming.label;
        }
        if !incoming.task.is_empty() {
            self.task = incoming.task;
        }
        if incoming.prompt.is_some() {
            self.prompt = incoming.prompt;
        }
        if incoming.answer.is_some() {
            self.answer = incoming.answer;
        }
        if incoming.state.is_some() {
            self.state = incoming.state;
        }
    }

    /// `Subagent · Explore`, or just `Subagent` without a label.
    #[must_use]
    pub fn title(&self) -> String {
        let label = self.label.trim();
        if label.is_empty() {
            String::from("Subagent")
        } else {
            format!("Subagent · {label}")
        }
    }
}

/// One entry of a message's tool list after nesting subagent calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolCallEntry<'a> {
    /// A call outside any subagent (or whose launch is not in this list).
    Call {
        /// Index into the message's tool calls.
        index: usize,
        /// The call.
        call: &'a ToolCallInfo,
    },
    /// A subagent launch with the calls made inside it, in order.
    Subagent {
        /// Index of the launch into the message's tool calls.
        index: usize,
        /// The launch call.
        launch: &'a ToolCallInfo,
        /// The calls the subagent made, with their indices.
        children: Vec<(usize, &'a ToolCallInfo)>,
    },
}

/// Nests each call made inside a subagent under its launch.
///
/// A child whose launch is missing from `calls` (for example, a launch in an earlier message)
/// stays top-level, so nothing disappears. Returns no allocation per call beyond the entries.
#[must_use]
pub fn group_tool_calls(calls: &[ToolCallInfo]) -> Vec<ToolCallEntry<'_>> {
    let mut entries: Vec<ToolCallEntry<'_>> = Vec::with_capacity(calls.len());
    for (index, call) in calls.iter().enumerate() {
        let parent = call
            .parent_call_id
            .as_deref()
            .filter(|id| *id != call.call_id);
        let slot = parent.and_then(|id| {
            entries.iter_mut().find_map(|entry| match entry {
                ToolCallEntry::Subagent {
                    launch, children, ..
                } if launch.call_id == id => Some(children),
                _ => None,
            })
        });
        match slot {
            Some(children) => children.push((index, call)),
            None if call.subagent.is_some() => entries.push(ToolCallEntry::Subagent {
                index,
                launch: call,
                children: Vec::new(),
            }),
            None => entries.push(ToolCallEntry::Call { index, call }),
        }
    }
    entries
}

/// Status shown for a subagent block.
///
/// The provider's own state wins. Without one, a launch that already completed (some providers
/// answer the launch at once and run the subagent afterwards) shows as running while any child
/// still runs.
#[must_use]
pub fn subagent_status(
    launch: &ToolCallInfo,
    children: &[(usize, &ToolCallInfo)],
) -> ToolCallStatus {
    match launch.subagent.as_ref().and_then(|info| info.state) {
        Some(SubagentState::Running) => ToolCallStatus::Running,
        Some(SubagentState::Completed) => ToolCallStatus::Completed,
        Some(SubagentState::Failed | SubagentState::Stopped) => ToolCallStatus::Failed,
        None if launch.status == ToolCallStatus::Completed
            && children.iter().any(|(_, child)| {
                matches!(
                    child.status,
                    ToolCallStatus::Running | ToolCallStatus::Pending
                )
            }) =>
        {
            ToolCallStatus::Running
        }
        None => launch.status,
    }
}

#[cfg(test)]
mod tests;
