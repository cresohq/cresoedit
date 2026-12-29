//! Sorts ACP session updates into the main agent's and those of its subagents.
//!
//! Providers mark subagent work differently:
//! - Claude: `_meta.claudeCode.parentToolUseId` on the subagent's calls.
//! - Qwen Code: `_meta.parentToolCallId` on the subagent's updates.
//! - `OpenCode`: `_meta["opencode/child-session"]` on the subagent's calls.
//! - Copilot: `_meta["github.com/copilot"].agentId` on the subagent's calls and text.
//! - Antigravity: the subagent's call IDs start with `<child id>:`.
//! - Grok: the subagent runs in a child session, announced with `subagent_spawned`.
//!
//! Links that the provider does not state (Copilot agent IDs, Antigravity prefixes, Grok and
//! `OpenCode` child sessions without a stated launch) go to the oldest launch without one.
//!
//! [`lifecycle`] keeps the state of subagents that go on after their launch was answered.

mod launch;
mod lifecycle;

use std::collections::{HashMap, HashSet};

use serde_json::Value;

pub(super) use self::lifecycle::{
    CLAUDE_MESSAGE_METHOD, COPILOT_EVENT_METHOD, claude_raw_messages, copilot_client_meta,
};
use self::lifecycle::{Lifecycle, Signal};
use super::mapping::acp_update_kind;
use crate::{ProviderId, SubagentInfo, SubagentState, ToolCallInfo, ToolCallStatus};

/// Where a session update belongs.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Route {
    /// The main agent's update; map it as usual.
    Main,
    /// Made inside the subagent started by this launch call. Only tool calls are kept.
    Child(String),
    /// Subagent work that is not shown on its own (text, thinking, usage of a subagent).
    Drop,
    /// A subagent lifecycle update, replaced by these updates of launch calls.
    Launches(Vec<ToolCallInfo>),
}

/// One session's subagent launches and the links to their work.
#[derive(Debug, Default)]
pub(super) struct SubagentRouter {
    /// Whether call ID prefixes name the subagent (Antigravity).
    prefix_links: bool,
    /// Launch call IDs in the order they started.
    launches: Vec<String>,
    /// Launch call IDs that a child session, agent ID, or call prefix already links to.
    linked: HashSet<String>,
    /// Child session ID, agent ID, or call ID prefix → launch call ID.
    links: HashMap<String, String>,
    /// Launches that failed, or ended their turn, before anything linked to them; nothing
    /// links to them any more.
    closed: HashSet<String>,
    /// Claude's handback calls, shown as the subagent's answer instead of a row.
    handbacks: HashSet<String>,
    /// States of subagents that go on after their launch was answered.
    lifecycle: Lifecycle,
}

impl SubagentRouter {
    pub(super) fn for_provider(provider: ProviderId) -> Self {
        Self {
            prefix_links: provider == ProviderId::Antigravity,
            ..Self::default()
        }
    }

    /// Sorts one `session/update` of the session `remote_session_id`.
    pub(super) fn route(&mut self, params: &Value, remote_session_id: &str) -> Route {
        let update = params.get("update").unwrap_or(params);
        let kind = acp_update_kind(update);
        if update.pointer("/_meta/subagentProgress") == Some(&Value::Bool(true)) {
            // Qwen reports a subagent's steps as updates of the launch call itself.
            return Route::Drop;
        }
        if let Some(route) = self.grok_lifecycle(kind, update) {
            return route;
        }
        let call_id = update.get("toolCallId").and_then(Value::as_str);
        if call_id.is_some_and(|id| self.handbacks.contains(id)) {
            // Later updates of a handback call no longer name the subagent.
            return Route::Drop;
        }
        let session = params.get("sessionId").and_then(Value::as_str);
        let parent = match session.filter(|id| !id.is_empty() && *id != remote_session_id) {
            Some(child_session) => match self.links.get(child_session) {
                Some(launch) => Some(launch.clone()),
                None => return Route::Drop,
            },
            None => self.stated_parent(update, remote_session_id),
        };
        let Some(parent) = parent else {
            return Route::Main;
        };
        if !is_tool_update(kind) {
            return Route::Drop;
        }
        if let Some(answer) = launch::handback_message(update) {
            if let Some(id) = call_id {
                self.handbacks.insert(id.to_owned());
            }
            let mut updates = Vec::from_iter(self.child_works(&parent));
            updates.push(launch_update(
                &parent,
                ToolCallStatus::Pending,
                SubagentInfo {
                    answer: Some(answer.to_owned()),
                    ..SubagentInfo::default()
                },
            ));
            return Route::Launches(updates);
        }
        Route::Child(parent)
    }

    /// Grok's subagent lifecycle in its own `_x.ai/session_notification` (sent instead of a
    /// `session/update` to clients like CresoEdit): the launch updates it stands for.
    pub(super) fn extension_notification(&mut self, params: &Value) -> Vec<ToolCallInfo> {
        let update = params.get("update").unwrap_or(params);
        match self.grok_lifecycle(acp_update_kind(update), update) {
            Some(Route::Launches(launches)) => launches,
            _ => Vec::new(),
        }
    }

    /// An agent's report about one of its subagents (see [`lifecycle`]): the launch update it
    /// stands for. A report that comes before its launch is kept for [`Self::annotate`].
    pub(super) fn lifecycle_notification(
        &mut self,
        method: &str,
        params: &Value,
    ) -> Option<ToolCallInfo> {
        let launch = self.lifecycle.apply(Signal::parse(method, params)?)?;
        self.launches
            .contains(&launch)
            .then(|| self.state_update(&launch))
            .flatten()
    }

    /// The subagent of `launch` made a call: the launch update that shows it works again, when
    /// its card says otherwise.
    pub(super) fn child_works(&mut self, launch: &str) -> Option<ToolCallInfo> {
        let changed = if self.launches.iter().any(|known| known == launch) {
            self.lifecycle.made_call(launch)
        } else {
            let adopted = self.lifecycle.adopt_launch(launch, &self.launches);
            if adopted {
                self.launches.push(launch.to_owned());
                self.linked.insert(launch.to_owned());
            }
            adopted
        };
        changed.then(|| self.state_update(launch)).flatten()
    }

    /// The launch update that carries the known state of `launch`.
    fn state_update(&self, launch: &str) -> Option<ToolCallInfo> {
        let state = self.lifecycle.state(launch)?;
        let status = match state {
            SubagentState::Running => ToolCallStatus::Running,
            SubagentState::Completed => ToolCallStatus::Completed,
            SubagentState::Failed | SubagentState::Stopped | SubagentState::Skipped => {
                ToolCallStatus::Failed
            }
        };
        let info = SubagentInfo {
            state: Some(state),
            ..SubagentInfo::default()
        };
        Some(launch_update(launch, status, info))
    }

    /// A prompt of ours went out.
    pub(super) const fn begin_turn(&mut self) {
        self.lifecycle.begin_turn();
    }

    /// The prompt turn ended: a launch that nothing linked to by now never will, so a later
    /// subagent's work is not attached to it. Returns the updates of the launches that end with
    /// the turn; `finished` is `false` for a turn that was cancelled or failed.
    pub(super) fn end_turn(&mut self, finished: bool) -> Vec<ToolCallInfo> {
        let open = self
            .launches
            .iter()
            .filter(|launch| !self.linked.contains(*launch))
            .cloned()
            .collect::<Vec<_>>();
        self.closed.extend(open);
        self.lifecycle
            .end_turn(finished)
            .iter()
            .filter_map(|launch| self.state_update(launch))
            .collect()
    }

    /// Marks a main-agent tool call that starts a subagent, and records its launch.
    pub(super) fn annotate(&mut self, update: &Value, tool: &mut ToolCallInfo) {
        let known = self.launches.contains(&tool.call_id);
        if !known && !launch::is_launch(update) {
            return;
        }
        if !known {
            self.launches.push(tool.call_id.clone());
        }
        if tool.status == ToolCallStatus::Failed && !self.linked.contains(&tool.call_id) {
            self.closed.insert(tool.call_id.clone());
        }
        if let Some(session) = launch::launched_session(update) {
            self.link(session, &tool.call_id);
        }
        if let Some(agent) = launch::background_agent_id(update) {
            self.link(agent, &tool.call_id);
        }
        let answered = tool.status == ToolCallStatus::Completed;
        if tool.status == ToolCallStatus::Failed {
            self.lifecycle.launch_failed(&tool.call_id);
        } else if let Some(started) = Signal::from_launch(&tool.call_id, update) {
            // A repeated answer does not start it again.
            if self.lifecycle.state(&tool.call_id).is_none() {
                self.lifecycle.apply(started);
            }
        } else if lifecycle::goes_on_after_launch(update) || (answered && self.prefix_links) {
            // Antigravity answers every launch at once.
            self.lifecycle.launch_answered(&tool.call_id);
        }
        tool.subagent = Some(SubagentInfo {
            state: self.lifecycle.state(&tool.call_id),
            ..launch::launch_info(update)
        });
    }

    /// The launch a subagent's update names, directly or through a link.
    fn stated_parent(&mut self, update: &Value, remote_session_id: &str) -> Option<String> {
        let meta = update.get("_meta");
        let direct = ["/claudeCode/parentToolUseId", "/parentToolCallId"]
            .iter()
            .find_map(|path| meta.and_then(|m| m.pointer(path)).and_then(Value::as_str));
        if let Some(id) = direct.filter(|id| !id.is_empty()) {
            return Some(id.to_owned());
        }
        let key = meta
            .and_then(|m| m.pointer("/opencode~1child-session/id"))
            .or_else(|| meta.and_then(|m| m.pointer("/github.com~1copilot/agentId")))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                self.prefix_links
                    .then(|| call_prefix(update, remote_session_id))
                    .flatten()
            })?;
        self.linked_launch(&key)
    }

    /// The launch `key` links to, linking it to the oldest unlinked launch the first time.
    fn linked_launch(&mut self, key: &str) -> Option<String> {
        if let Some(launch) = self.links.get(key) {
            return Some(launch.clone());
        }
        let launch = self
            .launches
            .iter()
            .find(|launch| !self.linked.contains(*launch) && !self.closed.contains(*launch))?
            .clone();
        self.link(key, &launch);
        Some(launch)
    }

    fn link(&mut self, key: &str, launch: &str) {
        if self.links.contains_key(key) {
            return;
        }
        self.links.insert(key.to_owned(), launch.to_owned());
        self.linked.insert(launch.to_owned());
    }

    /// Grok's `subagent_spawned`, `subagent_progress`, and `subagent_finished`.
    fn grok_lifecycle(&mut self, kind: &str, update: &Value) -> Option<Route> {
        let field = |name: &str| update.get(name).and_then(Value::as_str);
        match kind {
            "subagent_spawned" => {
                let child = field("child_session_id").or_else(|| field("subagent_id"))?;
                let info = SubagentInfo {
                    label: field("subagent_type").unwrap_or_default().to_owned(),
                    task: field("description").unwrap_or_default().to_owned(),
                    state: Some(SubagentState::Running),
                    ..SubagentInfo::default()
                };
                if let Some(launch) = self.linked_launch(child) {
                    return Some(Route::Launches(vec![launch_update(
                        &launch,
                        ToolCallStatus::Running,
                        info,
                    )]));
                }
                // No launch call to attach to: the spawn event becomes the block itself, so the
                // subagent's work still shows.
                let launch = format!("subagent:{child}");
                self.launches.push(launch.clone());
                self.link(child, &launch);
                let mut update = launch_update(&launch, ToolCallStatus::Running, info);
                update.name = String::from("subagent");
                Some(Route::Launches(vec![update]))
            }
            "subagent_progress" => Some(Route::Drop),
            "subagent_finished" => {
                let child = field("child_session_id").or_else(|| field("subagent_id"))?;
                let Some(launch) = self.links.get(child).cloned() else {
                    return Some(Route::Drop);
                };
                let (status, state) = match field("status").unwrap_or_default() {
                    "completed" => (ToolCallStatus::Completed, SubagentState::Completed),
                    "cancelled" | "canceled" | "stopped" => {
                        (ToolCallStatus::Failed, SubagentState::Stopped)
                    }
                    _ => (ToolCallStatus::Failed, SubagentState::Failed),
                };
                let info = SubagentInfo {
                    answer: field("output")
                        .filter(|text| !text.trim().is_empty())
                        .map(str::to_owned),
                    state: Some(state),
                    ..SubagentInfo::default()
                };
                Some(Route::Launches(vec![launch_update(&launch, status, info)]))
            }
            _ => None,
        }
    }
}

/// An update of the launch `call_id` that only changes its subagent details.
/// [`ToolCallStatus::Pending`] keeps the launch's status (see [`ToolCallInfo::merge_update`]).
fn launch_update(call_id: &str, status: ToolCallStatus, info: SubagentInfo) -> ToolCallInfo {
    ToolCallInfo {
        call_id: call_id.to_owned(),
        status,
        subagent: Some(info),
        ..ToolCallInfo::default()
    }
}

fn is_tool_update(kind: &str) -> bool {
    matches!(
        kind,
        "tool_call" | "tool_call_update" | "toolCall" | "toolCallUpdate"
    )
}

/// Antigravity's `<child id>:<call id>` prefix, when it is not the session's own.
fn call_prefix(update: &Value, remote_session_id: &str) -> Option<String> {
    let id = update.get("toolCallId").and_then(Value::as_str)?;
    let (prefix, rest) = id.split_once(':')?;
    (!prefix.is_empty() && !rest.is_empty() && prefix != remote_session_id)
        .then(|| prefix.to_owned())
}

#[cfg(test)]
mod tests;
