//! Waits for the `session/load` answer of a restored chat while still serving the agent and the
//! user: the replayed history, agent requests and their answers, and an agent that exits first.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use async_channel::Sender;
use serde_json::Value;
use tracing::debug;

use super::super::commands::parse_available_commands;
use super::super::mapping::{acp_title_update, acp_update_kind};
use super::{agent_request_event, answer_agent_request, handle_acp_server_request};
use crate::hub::SessionCommand;
use crate::protocol::jsonrpc::{IncomingRpc, JsonRpcProcess};
use crate::protocol::transport::SessionInput;
use crate::{AgentCommand, AgentError, AgentEvent, LocalSessionId, ProviderId};

/// Last stderr lines of the agent shown in an error when it exits.
pub(in crate::protocol::acp) const STDERR_TAIL_LINES: usize = 12;

/// Longest stderr line shown in an error, in characters.
const STDERR_LINE_MAX_CHARS: usize = 300;

/// What arrived while the chat was opened, kept for the event loop.
#[derive(Default)]
pub(in crate::protocol::acp) struct LoadReplay {
    /// Chat title the agent reported while replaying the loaded session.
    pub(super) title: Option<String>,
    /// Slash commands the agent reported while replaying the loaded session.
    pub(super) commands: Option<Vec<AgentCommand>>,
    /// User commands that are not answers, responses to other requests, and stderr lines, oldest
    /// first. The event loop handles them before anything newer.
    pub(in crate::protocol::acp) backlog: Vec<SessionInput>,
    /// Agent requests (permission prompts, plans) still waiting for the user, by request key.
    pub(in crate::protocol::acp) pending_requests: HashMap<String, Value>,
    /// Agent requests shown to the user during the load (request key, method, parameters).
    asked: Vec<(String, String, Value)>,
}

/// How waiting for `session/load` ended.
#[derive(Debug)]
pub(super) enum LoadEnd {
    /// The agent loaded the session and answered with this result.
    Loaded(Value),
    /// The agent refused the load, or did not answer in time.
    Failed(AgentError),
    /// The agent process exited before it answered, with this exit code.
    Exited(Option<i32>),
    /// The chat was closed while it loaded.
    Closed,
}

/// The session whose load is awaited and where its traffic goes.
pub(super) struct LoadContext<'a> {
    pub(super) local_id: LocalSessionId,
    pub(super) rpc: &'a JsonRpcProcess,
    pub(super) inputs: &'a Receiver<SessionInput>,
    pub(super) event_tx: &'a Sender<AgentEvent>,
}

/// Waits for the response to the `session/load` request `load_id` of `remote_session_id`.
///
/// Agent requests reach the user right away and their answers go back to the agent, so an agent
/// that asks before it answers the load does not stall. `timeout` bounds every stretch in which
/// the agent, not the user, has to act. Without `load_id` (the request could not be written)
/// this only waits for the agent's exit.
pub(super) fn wait_for_load(
    ctx: &LoadContext<'_>,
    remote_session_id: &str,
    load_id: Option<u64>,
    timeout: Duration,
) -> (LoadEnd, LoadReplay) {
    let mut replay = LoadReplay::default();
    let mut deadline = Instant::now() + timeout;
    loop {
        let received = if replay.pending_requests.is_empty() {
            ctx.inputs
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        } else {
            // The user decides: the agent's time starts again once the request is answered.
            let input = ctx
                .inputs
                .recv()
                .map_err(|_| RecvTimeoutError::Disconnected);
            deadline = Instant::now() + timeout;
            input
        };
        let input = match received {
            Ok(input) => input,
            Err(RecvTimeoutError::Timeout) => {
                let timed_out = AgentError::Timeout(String::from("session/load"));
                return (LoadEnd::Failed(timed_out), replay);
            }
            Err(RecvTimeoutError::Disconnected) => return (LoadEnd::Closed, replay),
        };
        if let Some(end) = replay.apply(ctx, remote_session_id, load_id, input) {
            return (end, replay);
        }
    }
}

impl LoadReplay {
    /// Handles one input that arrived during the load; returns how the load ended, if it did.
    fn apply(
        &mut self,
        ctx: &LoadContext<'_>,
        remote_session_id: &str,
        load_id: Option<u64>,
        input: SessionInput,
    ) -> Option<LoadEnd> {
        match input {
            SessionInput::Rpc(IncomingRpc::Response { id, outcome }) if Some(id) == load_id => {
                return Some(match outcome {
                    Ok(result) => LoadEnd::Loaded(result),
                    Err(message) => LoadEnd::Failed(AgentError::Protocol(message)),
                });
            }
            SessionInput::Rpc(IncomingRpc::Exited(code)) => return Some(LoadEnd::Exited(code)),
            SessionInput::Command(SessionCommand::Close) => return Some(LoadEnd::Closed),
            SessionInput::Rpc(IncomingRpc::Notification { method, params, .. }) => {
                self.apply_notification(&method, &params, remote_session_id);
            }
            SessionInput::Rpc(IncomingRpc::ServerRequest { id, method, params }) => {
                let req_key = id.to_string();
                handle_acp_server_request(
                    ctx.local_id,
                    id,
                    &method,
                    &params,
                    ctx.rpc,
                    &mut self.pending_requests,
                    ctx.event_tx,
                );
                if self.pending_requests.contains_key(&req_key) {
                    self.asked.push((req_key, method, params));
                }
            }
            SessionInput::Command(cmd) => {
                let pending = &mut self.pending_requests;
                if let Some(cmd) =
                    answer_agent_request(ctx.local_id, ctx.rpc, cmd, pending, ctx.event_tx)
                {
                    self.backlog.push(SessionInput::Command(cmd));
                }
            }
            frame
            @ SessionInput::Rpc(IncomingRpc::Response { .. } | IncomingRpc::StderrLine(_)) => {
                self.backlog.push(frame);
            }
        }
        None
    }

    /// Discards replayed messages already persisted by CresoEdit, keeping the provider's title
    /// and slash commands.
    fn apply_notification(&mut self, method: &str, params: &Value, remote_session_id: &str) {
        if method != "session/update" {
            debug!(method, "Skipped ACP notification during session/load");
            return;
        }
        if let Some(name) = acp_title_update(params, remote_session_id) {
            self.title = Some(name.to_owned());
        }
        let update = params.get("update").unwrap_or(params);
        if matches!(
            acp_update_kind(update),
            "available_commands_update" | "availableCommandsUpdate"
        ) {
            self.commands = Some(parse_available_commands(update));
        }
    }

    /// Forgets what the replay of a session that then failed to load reported, including its
    /// unanswered requests: the fresh session cannot answer them.
    pub(super) fn forget_session_details(&mut self) {
        self.title = None;
        self.commands = None;
        self.pending_requests.clear();
        self.asked.clear();
    }

    /// Events that show the requests still unanswered once the session is connected again.
    ///
    /// The chat counts as idle when it connects, so a request asked while it loaded is shown
    /// once more to keep it waiting for approval.
    pub(super) fn unanswered_request_events(
        &mut self,
        local_id: LocalSessionId,
    ) -> Vec<AgentEvent> {
        let asked = std::mem::take(&mut self.asked);
        asked
            .into_iter()
            .filter(|(key, _, _)| self.pending_requests.contains_key(key))
            .filter_map(|(key, method, params)| {
                agent_request_event(local_id, key, &method, &params)
            })
            .collect()
    }

    /// Adds what arrived after this replay ended, keeping the order.
    pub(super) fn append(&mut self, later: Self) {
        self.backlog.extend(later.backlog);
        self.pending_requests.extend(later.pending_requests);
        self.asked.extend(later.asked);
    }
}

/// Error shown when the agent exits before it answers the load of a restored chat.
pub(super) fn load_exit_message(
    provider: ProviderId,
    exit_code: Option<i32>,
    backlog: &[SessionInput],
) -> String {
    let code = exit_code.map_or_default(|code| format!(" (exit code {code})"));
    let mut message = format!(
        "{} exited while restoring the chat{code}",
        provider.display_name()
    );
    let stderr: Vec<&str> = backlog
        .iter()
        .filter_map(|input| match input {
            SessionInput::Rpc(IncomingRpc::StderrLine(line)) => Some(line.as_str()),
            _ => None,
        })
        .filter(|line| !line.trim().is_empty())
        .collect();
    let tail = stderr
        .get(stderr.len().saturating_sub(STDERR_TAIL_LINES)..)
        .unwrap_or_default();
    for line in tail {
        message.push('\n');
        message.push_str(&safe_stderr_line(line));
    }
    message
}

/// `line` without terminal escape sequences and control characters, cut to a readable length.
fn safe_stderr_line(line: &str) -> String {
    let mut safe = String::with_capacity(line.len().min(STDERR_LINE_MAX_CHARS));
    let mut chars = line.trim_end().chars().peekable();
    let mut kept = 0_usize;
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            // CSI sequence: `ESC [` parameters, then one final byte in `@`..=`~`.
            if chars.next_if_eq(&'[').is_some() {
                while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {}
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        if kept == STDERR_LINE_MAX_CHARS {
            safe.push('…');
            break;
        }
        safe.push(ch);
        kept = kept.saturating_add(1);
    }
    safe
}

#[cfg(test)]
mod tests;
