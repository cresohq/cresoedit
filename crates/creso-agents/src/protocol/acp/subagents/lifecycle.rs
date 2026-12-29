//! Keeps the state of subagents whose launch call is answered before they are done.
//!
//! Such a launch looks finished while its subagent has only started, so the state comes from:
//! - Claude: Claude Code's own `task_*` messages, which the adapter passes on as
//!   `_claude/sdkMessage` when the session asks for them ([`claude_raw_messages`]). Its
//!   `async_task_*` updates leave subagents out.
//! - Copilot: `subagent.*` events in `github.com/copilot/sessionEvent`, sent to a client that
//!   asks for them ([`copilot_client_meta`]).
//! - Qwen Code: the launch's result, and a notice with `_meta.backgroundTask` at the end.
//! - Antigravity, Cursor, `OpenCode`, and older versions of Claude and Copilot report no end. Their
//!   subagent counts as working until the turn ends, and again when it makes calls in a later one.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::SubagentState;
use crate::protocol::json_text::text;

/// Carries the Claude Code messages asked for with [`claude_raw_messages`].
pub(in crate::protocol::acp) const CLAUDE_MESSAGE_METHOD: &str = "_claude/sdkMessage";
/// Carries the Copilot events asked for with [`copilot_client_meta`].
pub(in crate::protocol::acp) const COPILOT_EVENT_METHOD: &str = "github.com/copilot/sessionEvent";

/// Start of Qwen Code's answer to the launch of a background subagent.
const QWEN_LAUNCHED: &str = "Background agent launched successfully";

/// The Claude Code messages a session asks for (`_meta.claudeCode.emitRawSDKMessages`).
pub(in crate::protocol::acp) fn claude_raw_messages() -> Value {
    json!([
        { "type": "system", "subtype": "task_started" },
        { "type": "system", "subtype": "task_updated" },
        { "type": "system", "subtype": "task_notification" },
    ])
}

/// Client capability `_meta` that subscribes to Copilot's subagent events.
pub(in crate::protocol::acp) fn copilot_client_meta() -> Value {
    json!({ "github.com/copilot": {
        "events": ["subagent.started", "subagent.completed", "subagent.failed"],
    } })
}

/// What an agent says about one of its subagents.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Signal {
    /// The agent's ID of the subagent, the same when it is resumed.
    agent: String,
    /// The call that started or resumed it.
    call: Option<String>,
    /// The run this is about; a resumed subagent has a new one.
    run: Option<String>,
    change: Change,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    Started {
        background: bool,
    },
    /// Works again without a new start.
    Resumed,
    MovedToBackground,
    Ended(SubagentState),
}

impl Signal {
    /// Reads a subagent signal from a notification; `None` for everything else.
    pub(super) fn parse(method: &str, params: &Value) -> Option<Self> {
        match method {
            CLAUDE_MESSAGE_METHOD => Self::from_claude(params.get("message")?),
            COPILOT_EVENT_METHOD => Self::from_copilot(params),
            "session/update" => Self::from_qwen_notice(params.get("update")?),
            _ => None,
        }
    }

    /// The answer to a launch, when it starts a subagent whose end is reported (Qwen Code).
    pub(super) fn from_launch(call_id: &str, update: &Value) -> Option<Self> {
        let blocks = update.get("content").and_then(Value::as_array)?;
        let launched = blocks
            .iter()
            .filter_map(|block| block.pointer("/content/text").and_then(Value::as_str))
            .any(|answer| answer.starts_with(QWEN_LAUNCHED));
        launched.then(|| Self {
            agent: call_id.to_owned(),
            call: Some(call_id.to_owned()),
            run: None,
            change: Change::Started { background: true },
        })
    }

    fn from_qwen_notice(update: &Value) -> Option<Self> {
        let task = update.pointer("/_meta/backgroundTask")?;
        if text(task, "kind")? != "agent" {
            return None;
        }
        Some(Self {
            agent: text(task, "toolUseId")?.to_owned(),
            call: None,
            run: None,
            change: Change::Ended(ended_state(text(task, "status")?)?),
        })
    }

    fn from_claude(message: &Value) -> Option<Self> {
        let change = match text(message, "subtype")? {
            "task_started" => {
                // Shell commands and monitors are tasks too.
                let is_agent = text(message, "subagent_type").is_some()
                    || text(message, "task_type") == Some("local_agent");
                is_agent.then(|| Change::Started {
                    background: message.get("is_backgrounded") == Some(&Value::Bool(true)),
                })?
            }
            "task_updated" => {
                let patch = message.get("patch")?;
                match text(patch, "status").and_then(ended_state) {
                    Some(state) => Change::Ended(state),
                    None if text(patch, "status") == Some("running") => Change::Resumed,
                    None if patch.get("is_backgrounded") == Some(&Value::Bool(true)) => {
                        Change::MovedToBackground
                    }
                    None => return None,
                }
            }
            "task_notification" => Change::Ended(ended_state(text(message, "status")?)?),
            _ => return None,
        };
        Some(Self {
            agent: text(message, "task_id")?.to_owned(),
            call: text(message, "tool_use_id").map(str::to_owned),
            run: text(message, "run_id").map(str::to_owned),
            change,
        })
    }

    fn from_copilot(event: &Value) -> Option<Self> {
        let data = event.get("data")?;
        let change = match text(event, "type")? {
            "subagent.started" => Change::Started {
                background: text(data, "executionMode") == Some("background"),
            },
            "subagent.completed" if data.get("cancelled") == Some(&Value::Bool(true)) => {
                Change::Ended(SubagentState::Stopped)
            }
            "subagent.completed" => Change::Ended(SubagentState::Completed),
            "subagent.failed" => Change::Ended(SubagentState::Failed),
            _ => return None,
        };
        Some(Self {
            agent: text(event, "agentId")?.to_owned(),
            call: text(data, "toolCallId").map(str::to_owned),
            run: None,
            change,
        })
    }
}

/// The end a task status of Claude Code or Qwen Code names; `None` while the task goes on.
fn ended_state(status: &str) -> Option<SubagentState> {
    match status {
        "completed" => Some(SubagentState::Completed),
        "failed" => Some(SubagentState::Failed),
        "killed" | "stopped" | "cancelled" => Some(SubagentState::Stopped),
        _ => None,
    }
}

/// Whether this update of a launch says that its subagent goes on in the background.
pub(super) fn goes_on_after_launch(update: &Value) -> bool {
    let is_true = |path: &str| update.pointer(path) == Some(&Value::Bool(true));
    is_true("/_meta/claudeCode/toolResponse/isAsync")
        || is_true("/rawOutput/isBackground")
        || update
            .pointer("/rawOutput/metadata/status")
            .and_then(Value::as_str)
            == Some("running")
        || super::launch::background_agent_id(update).is_some()
}

/// A subagent the agent reports on.
#[derive(Debug)]
struct Agent {
    launch: String,
    run: Option<String>,
    state: SubagentState,
    /// Works apart from its launch call. Otherwise the call's own status tells its state.
    background: bool,
}

#[derive(Debug, Clone, Copy)]
struct LaunchState {
    state: SubagentState,
    /// Nobody reports the end: it comes with the end of the turn.
    until_turn_end: bool,
}

/// The states of one session's background subagents, by launch call ID.
#[derive(Debug, Default)]
pub(super) struct Lifecycle {
    agents: HashMap<String, Agent>,
    states: HashMap<String, LaunchState>,
    /// A prompt of ours runs, so an end of turn will follow.
    turn_open: bool,
}

impl Lifecycle {
    pub(super) fn state(&self, launch: &str) -> Option<SubagentState> {
        self.states.get(launch).map(|known| known.state)
    }

    /// Applies a signal; returns the launch whose state changed.
    pub(super) fn apply(&mut self, signal: Signal) -> Option<String> {
        if !self.agents.contains_key(&signal.agent) {
            let Change::Started { background } = signal.change else {
                return None;
            };
            let agent = Agent {
                launch: signal.call?,
                run: None,
                state: SubagentState::Running,
                background,
            };
            self.agents.insert(signal.agent.clone(), agent);
        }
        // Resumed by another call, a subagent stays on the card of its launch.
        let agent = self.agents.get_mut(&signal.agent)?;
        if let Some(run) = signal.run {
            // Run IDs sort by time: this is about a run before the one already known.
            if agent.run.as_ref().is_some_and(|latest| run < *latest) {
                return None;
            }
            agent.run = Some(run);
        }
        match signal.change {
            Change::Started { background } => {
                agent.state = SubagentState::Running;
                agent.background |= background;
            }
            Change::Resumed => agent.state = SubagentState::Running,
            Change::MovedToBackground => agent.background = true,
            Change::Ended(state) => agent.state = state,
        }
        if !agent.background {
            return None;
        }
        let (launch, state) = (agent.launch.clone(), agent.state);
        self.set(&launch, state, false).then_some(launch)
    }

    /// The launch was answered while its subagent goes on. Without a report about the subagent,
    /// it counts as working until the turn ends.
    pub(super) fn launch_answered(&mut self, launch: &str) {
        if self.states.contains_key(launch) {
            return;
        }
        let reported = self
            .agents
            .values_mut()
            .find(|agent| agent.launch == launch);
        if let Some(agent) = reported {
            agent.background = true;
            let state = agent.state;
            self.set(launch, state, false);
        } else if self.turn_open {
            self.set(launch, SubagentState::Running, true);
        }
    }

    /// The launch call failed: its subagent does not work, whatever was known before.
    pub(super) fn launch_failed(&mut self, launch: &str) {
        if self.states.contains_key(launch) {
            self.set(launch, SubagentState::Failed, false);
        }
    }

    /// The subagent of `launch` made a call. Returns `true` when that shows it works again.
    pub(super) fn made_call(&mut self, launch: &str) -> bool {
        self.turn_open
            && self
                .states
                .get(launch)
                .is_some_and(|known| known.until_turn_end)
            && self.set(launch, SubagentState::Running, true)
    }

    /// A subagent works under the launch `launch` of an earlier process. When only one reported
    /// subagent has no launch in `known`, it is that one: resumed after the chat was reopened,
    /// it is reported with the call that resumed it. Returns `true` when it was matched.
    pub(super) fn adopt_launch(&mut self, launch: &str, known: &[String]) -> bool {
        let mut unmatched = self
            .agents
            .values_mut()
            .filter(|agent| !known.contains(&agent.launch));
        let (Some(agent), None) = (unmatched.next(), unmatched.next()) else {
            return false;
        };
        let reported = std::mem::replace(&mut agent.launch, launch.to_owned());
        if let Some(state) = self.states.remove(&reported) {
            self.states.insert(launch.to_owned(), state);
        }
        true
    }

    pub(super) const fn begin_turn(&mut self) {
        self.turn_open = true;
    }

    /// Ends the subagents that work until the turn ends; returns their launches.
    pub(super) fn end_turn(&mut self, finished: bool) -> Vec<String> {
        self.turn_open = false;
        let state = if finished {
            SubagentState::Completed
        } else {
            SubagentState::Stopped
        };
        let mut ended = Vec::new();
        for (launch, known) in &mut self.states {
            if known.until_turn_end && known.state == SubagentState::Running {
                known.state = state;
                ended.push(launch.clone());
            }
        }
        ended
    }

    fn set(&mut self, launch: &str, state: SubagentState, until_turn_end: bool) -> bool {
        let next = LaunchState {
            state,
            until_turn_end,
        };
        let previous = self.states.insert(launch.to_owned(), next);
        previous.is_none_or(|known| known.state != state)
    }
}

#[cfg(test)]
mod tests;
