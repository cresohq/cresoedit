//! Subagents: tool calls that hand work to another agent, and the calls that agent makes.
//!
//! A launch is a [`ToolCallInfo`] with [`ToolCallInfo::subagent`] set. Calls made inside the
//! subagent name the launch in [`ToolCallInfo::parent_call_id`]. [`group_tool_calls`] nests them
//! for display.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{ChatMessage, ToolCallInfo, ToolCallStatus};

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
    /// No agent could run the task (CresoEdit delegation); the delegating agent did it itself.
    Skipped,
}

/// Status shown for a subagent block ([`subagent_status`]).
///
/// Like [`ToolCallStatus`], plus [`SubagentStatus::Stopped`], so a deliberate stop does not look
/// like an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubagentStatus {
    /// The subagent waits to start.
    Pending,
    /// The subagent works.
    Running,
    /// The subagent finished its task.
    Completed,
    /// The subagent ended with an error or timed out.
    Failed,
    /// The subagent was stopped by the user or its provider.
    Stopped,
    /// No agent could run the task, so it never started.
    Skipped,
}

impl From<ToolCallStatus> for SubagentStatus {
    fn from(status: ToolCallStatus) -> Self {
        match status {
            ToolCallStatus::Pending => Self::Pending,
            ToolCallStatus::Running => Self::Running,
            ToolCallStatus::Completed => Self::Completed,
            ToolCallStatus::Failed => Self::Failed,
        }
    }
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
    /// The agent CresoEdit started for a delegated subtask (`Codex · Work · gpt-5`); `None` for
    /// a provider's own subagents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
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
        if incoming.agent.is_some() {
            self.agent = incoming.agent;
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
    // Launch call ID → index of the block it belongs to. A launch made inside a subagent
    // belongs to the outer block, so its own calls land there too.
    let mut blocks: Vec<(&str, usize)> = Vec::new();
    for (index, call) in calls.iter().enumerate() {
        let parent = call
            .parent_call_id
            .as_deref()
            .filter(|id| *id != call.call_id)
            .and_then(|id| blocks.iter().find(|(launch, _)| *launch == id))
            .map(|&(_, block)| block);
        let slot = parent.and_then(|block| match entries.get_mut(block) {
            Some(ToolCallEntry::Subagent { children, .. }) => Some((block, children)),
            _ => None,
        });
        match slot {
            Some((block, children)) => {
                children.push((index, call));
                if call.subagent.is_some() {
                    blocks.push((&call.call_id, block));
                }
            }
            None if call.subagent.is_some() => {
                blocks.push((&call.call_id, entries.len()));
                entries.push(ToolCallEntry::Subagent {
                    index,
                    launch: call,
                    children: Vec::new(),
                });
            }
            None => entries.push(ToolCallEntry::Call { index, call }),
        }
    }
    entries
}

/// A subagent launch with the calls made inside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentBlock<'a> {
    /// Index of the launch into the message's tool calls.
    pub index: usize,
    /// The launch call.
    pub launch: &'a ToolCallInfo,
    /// The calls the subagent made, with their indices.
    pub children: Vec<(usize, &'a ToolCallInfo)>,
}

impl SubagentBlock<'_> {
    /// Status shown for the block; see [`subagent_status`].
    #[must_use]
    pub fn status(&self) -> SubagentStatus {
        subagent_status(self.launch, &self.children)
    }

    /// Whether the subagent still works or waits to start.
    #[must_use]
    pub fn is_active(&self) -> bool {
        matches!(
            self.status(),
            SubagentStatus::Running | SubagentStatus::Pending
        )
    }
}

/// A message's tool list split for display: plain calls and subagent blocks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SplitToolCalls<'a> {
    /// Calls outside any subagent, in order, with their indices.
    pub calls: Vec<(usize, &'a ToolCallInfo)>,
    /// Subagent blocks in launch order.
    pub subagents: Vec<SubagentBlock<'a>>,
}

/// Splits a message's tool calls into plain calls and subagent blocks ([`group_tool_calls`]).
///
/// Allocates nothing for subagents when the message launched none.
#[must_use]
pub fn split_tool_calls(calls: &[ToolCallInfo]) -> SplitToolCalls<'_> {
    let mut split = SplitToolCalls {
        calls: Vec::with_capacity(calls.len()),
        subagents: Vec::new(),
    };
    for entry in group_tool_calls(calls) {
        match entry {
            ToolCallEntry::Call { index, call } => split.calls.push((index, call)),
            ToolCallEntry::Subagent {
                index,
                launch,
                children,
            } => split.subagents.push(SubagentBlock {
                index,
                launch,
                children,
            }),
        }
    }
    split
}

/// A subagent that still works, and the message that holds its launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveSubagent<'a> {
    /// ID of the message with the launch.
    pub message_id: u64,
    /// The subagent's block in that message.
    pub block: SubagentBlock<'a>,
}

/// Subagents that run or wait to start, oldest first.
///
/// Messages without a subagent launch are skipped after one look at their calls, so chats
/// without subagents allocate nothing.
#[must_use]
pub fn active_subagents(messages: &[Arc<ChatMessage>]) -> Vec<ActiveSubagent<'_>> {
    let mut active = Vec::new();
    for message in messages {
        if !message
            .tool_calls
            .iter()
            .any(|call| call.subagent.is_some())
        {
            continue;
        }
        active.extend(
            split_tool_calls(&message.tool_calls)
                .subagents
                .into_iter()
                .filter(SubagentBlock::is_active)
                .map(|block| ActiveSubagent {
                    message_id: message.id,
                    block,
                }),
        );
    }
    active
}

/// Ends the subagents that can no longer work because their agent's process is gone.
///
/// Nothing else would, as the process reported their state. They show as stopped, and calls
/// they left open as failed. Runs CresoEdit started itself ([`SubagentInfo::agent`]) have an end
/// of their own.
pub fn stop_orphaned_subagents(messages: &mut [Arc<ChatMessage>]) {
    for message in messages {
        let mut orphaned = Vec::new();
        let mut launches = Vec::new();
        for block in split_tool_calls(&message.tool_calls).subagents {
            let own_run = block
                .launch
                .subagent
                .as_ref()
                .is_some_and(|info| info.agent.is_some());
            if !own_run && block.is_active() {
                launches.push(block.index);
                orphaned.push(block.index);
                orphaned.extend(block.children.iter().map(|(index, _)| *index));
            }
        }
        if orphaned.is_empty() {
            continue;
        }
        let calls = &mut Arc::make_mut(message).tool_calls;
        for index in orphaned {
            let Some(call) = calls.get_mut(index) else {
                continue;
            };
            let open = matches!(
                call.status,
                ToolCallStatus::Pending | ToolCallStatus::Running
            );
            if open {
                call.status = ToolCallStatus::Failed;
            }
            // A subagent inside the block may have ended on its own.
            if let Some(info) = call.subagent.as_mut()
                && (open || launches.contains(&index) || info.state == Some(SubagentState::Running))
            {
                info.state = Some(SubagentState::Stopped);
            }
        }
    }
}

/// Puts an update that belongs to a subagent into the message that holds its launch.
///
/// A subagent can keep working after the turn that launched it (background subagents, or a
/// subagent that ends after the main reply). Its launch updates and calls then belong to the
/// launch's message, not to a new one. Returns the update when no message holds the launch, so
/// the caller adds it to the current message as usual.
pub fn place_in_launch_message(
    messages: &mut [Arc<ChatMessage>],
    incoming: ToolCallInfo,
) -> Option<ToolCallInfo> {
    let launch_id = if incoming.subagent.is_some() {
        incoming.call_id.as_str()
    } else {
        match incoming.parent_call_id.as_deref() {
            Some(parent) => parent,
            None => return Some(incoming),
        }
    };
    let Some(message) = messages.iter_mut().rev().find(|message| {
        message
            .tool_calls
            .iter()
            .any(|call| call.call_id == launch_id && call.subagent.is_some())
    }) else {
        return Some(incoming);
    };
    let calls = &mut Arc::make_mut(message).tool_calls;
    match calls
        .iter_mut()
        .find(|call| call.call_id == incoming.call_id)
    {
        Some(known) => known.merge_update(incoming),
        None => calls.push(incoming.into_new_call()),
    }
    None
}

/// Status shown for a subagent block.
///
/// The provider's own state wins, and a stopped subagent shows as stopped, not failed. Without
/// one, a launch that already completed (some providers answer the launch at once and run the
/// subagent afterwards) shows as running while any child still runs, and a launch still marked
/// pending shows as running once the subagent made a call.
#[must_use]
pub fn subagent_status(
    launch: &ToolCallInfo,
    children: &[(usize, &ToolCallInfo)],
) -> SubagentStatus {
    match launch.subagent.as_ref().and_then(|info| info.state) {
        Some(SubagentState::Running) => SubagentStatus::Running,
        Some(SubagentState::Completed) => SubagentStatus::Completed,
        Some(SubagentState::Failed) => SubagentStatus::Failed,
        Some(SubagentState::Stopped) => SubagentStatus::Stopped,
        Some(SubagentState::Skipped) => SubagentStatus::Skipped,
        // Some providers never mark the launch as running; its calls show the subagent works.
        None if launch.status == ToolCallStatus::Pending && !children.is_empty() => {
            SubagentStatus::Running
        }
        None if launch.status == ToolCallStatus::Completed
            && children.iter().any(|(_, child)| {
                matches!(
                    child.status,
                    ToolCallStatus::Running | ToolCallStatus::Pending
                )
            }) =>
        {
            SubagentStatus::Running
        }
        None => launch.status.into(),
    }
}

#[cfg(test)]
mod tests;
