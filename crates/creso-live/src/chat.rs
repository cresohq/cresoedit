//! Follows the chat of a call: what is written in it, what its agent does, and what it asks the
//! user.

mod request;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::{Duration, Instant};

use creso_agents::{ChatMessage, ChatMessageRole};
use creso_remote::{ChatDetailDto, LiveRequest, RemoteBridge, RemoteRunState};

pub(crate) use request::answer;
use request::waiting_request;

/// How long the chat may be missing from its project before it counts as closed.
const MISSING_LIMIT: Duration = Duration::from_secs(3);
/// The same for the whole project, for example while its program changes to a new version.
const PROJECT_MISSING_LIMIT: Duration = Duration::from_secs(20);

/// What the agent does with a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Activity {
    /// It reads or searches.
    Reading,
    /// It changes files.
    Editing,
    /// It runs a command.
    Running,
    Other,
}

impl Activity {
    /// Reads the name of a tool. Every agent has its own names.
    fn of(tool: &str) -> Self {
        let tool = tool.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| tool.contains(word));
        if has(&["edit", "write", "patch", "replace", "create"]) {
            Self::Editing
        } else if has(&["bash", "exec", "command", "shell", "terminal"]) {
            Self::Running
        } else if has(&["read", "grep", "glob", "search", "list", "find", "fetch"]) {
            Self::Reading
        } else {
            Self::Other
        }
    }
}

/// Something that happened in the chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ChatEvent {
    /// The chat was found.
    Joined { working: bool },
    /// A message to the agent, from this call or anywhere else.
    Message(String),
    /// The agent began to work.
    Working,
    /// The agent wrote more.
    Text(String),
    /// The agent used another tool.
    Tool(Activity),
    /// The agent stopped working.
    Ended { error: Option<String> },
    /// The agent waits for the user.
    Request(Box<LiveRequest>),
    /// The request with this ID no longer waits.
    RequestGone(String),
    /// The chat was closed or archived.
    Gone,
}

/// How much of a reply is known.
#[derive(Debug, Clone, Copy)]
struct Written {
    message: u64,
    text: usize,
    tools: usize,
}

/// What is known about the chat.
#[derive(Debug, Default)]
struct Known {
    /// ID of the newest message.
    newest: Option<u64>,
    reply: Option<Written>,
    working: bool,
    error: Option<String>,
    request: Option<LiveRequest>,
    request_number: u64,
}

/// The chat of a call.
#[derive(Debug)]
pub(crate) struct Chat {
    pub(crate) workspace_id: String,
    pub(crate) id: String,
    call_id: String,
    /// `None` until it was found.
    known: Option<Known>,
    /// The state of the chats that was looked at last.
    revision: Option<(u64, bool)>,
    missing_since: Option<Instant>,
}

impl Chat {
    pub(crate) const fn new(workspace_id: String, id: String, call_id: String) -> Self {
        Self {
            workspace_id,
            id,
            call_id,
            known: None,
            revision: None,
            missing_since: None,
        }
    }

    /// What happened since the last look. Costs nothing while the chats stay the same.
    pub(crate) fn look(&mut self, bridge: &RemoteBridge, now: Instant) -> Vec<ChatEvent> {
        let revision = (bridge.chat_revision(), bridge.allow_approvals());
        if self.revision == Some(revision) && self.missing_since.is_none() {
            return Vec::new();
        }
        self.revision = Some(revision);
        let Some(chat) = bridge.active_chat_detail(&self.workspace_id, &self.id) else {
            let since = *self.missing_since.get_or_insert(now);
            let mut projects = bridge.list_workspaces().into_iter();
            let limit = if projects.any(|project| project.id == self.workspace_id) {
                MISSING_LIMIT
            } else {
                PROJECT_MISSING_LIMIT
            };
            let is_gone = now.duration_since(since) >= limit;
            return is_gone.then_some(ChatEvent::Gone).into_iter().collect();
        };
        self.missing_since = None;
        let mut events = Vec::new();
        if let Some(known) = &mut self.known {
            if known.newest > newest_message(&chat) {
                // The user went back to an earlier message.
                (known.newest, known.reply) = (newest_message(&chat), None);
            }
            known.follow(&chat, &mut events);
        } else {
            let known = Known::join(&chat);
            events.push(ChatEvent::Joined {
                working: known.working,
            });
            self.known = Some(known);
        }
        if let Some(known) = &mut self.known {
            let waits = chat.pending_permission.is_some() || chat.pending_plan.is_some();
            let mut request = waits
                .then(|| {
                    waiting_request(
                        bridge,
                        &self.workspace_id,
                        chat,
                        format!("{}-{}", self.call_id, known.request_number),
                    )
                })
                .flatten();
            if known.request != request {
                events.extend(
                    known
                        .request
                        .take()
                        .map(|old| ChatEvent::RequestGone(old.id)),
                );
                // Agents can reuse an ID for a different request. An answer to the old
                // question must never approve its replacement.
                if let Some(new) = &mut request {
                    known.request_number += 1;
                    // An unconfirmed answer may be repeated after a reconnect to a new call.
                    new.id = format!("{}-{}", self.call_id, known.request_number);
                }
                known.request.clone_from(&request);
                events.extend(request.map(Box::new).map(ChatEvent::Request));
            }
        }
        events
    }
}

impl Known {
    /// What a call that starts now need not tell.
    fn join(chat: &ChatDetailDto) -> Self {
        let working = is_working(chat);
        let reply = chat
            .messages
            .last()
            .filter(|last| working && last.role == ChatMessageRole::Assistant);
        Self {
            newest: newest_message(chat),
            reply: reply.map(|reply| Written {
                message: reply.id,
                // The paragraph being written may be the beginning of the result.
                text: last_paragraph(&reply.text).0,
                tools: tools_of(reply),
            }),
            working,
            error: error_of(chat),
            request: None,
            request_number: 0,
        }
    }

    fn follow(&mut self, chat: &ChatDetailDto, events: &mut Vec<ChatEvent>) {
        let is_new = |message: &&Arc<ChatMessage>| Some(message.id) > self.newest;
        let first_new = chat.messages.iter().rev().take_while(is_new).count();
        let known = self.reply;
        let old = known.and_then(|reply| {
            let mut messages = chat.messages.iter().rev();
            messages.find(|message| message.id == reply.message)
        });
        if let Some(message) = old {
            self.read_reply(message, events);
        }
        for message in chat.messages.iter().skip(chat.messages.len() - first_new) {
            self.newest = Some(message.id);
            match message.role {
                ChatMessageRole::User => {
                    self.reply = None;
                    events.push(ChatEvent::Message(message.text.trim().to_owned()));
                }
                ChatMessageRole::Assistant => {
                    self.begin(events);
                    self.reply = Some(Written {
                        message: message.id,
                        text: 0,
                        tools: 0,
                    });
                    self.read_reply(message, events);
                }
                ChatMessageRole::System => {}
            }
        }
        let error = error_of(chat);
        let is_new_error = error.is_some() && (error != self.error || first_new > 0);
        if is_working(chat) {
            self.begin(events);
        } else if std::mem::take(&mut self.working) || is_new_error {
            events.push(ChatEvent::Ended {
                error: error.clone(),
            });
        }
        self.error = error;
    }

    fn begin(&mut self, events: &mut Vec<ChatEvent>) {
        if !std::mem::replace(&mut self.working, true) {
            events.push(ChatEvent::Working);
        }
    }

    /// Tells what was added to a reply. Text after a tool is a paragraph of its own.
    fn read_reply(&mut self, message: &ChatMessage, events: &mut Vec<ChatEvent>) {
        let Some(reply) = &mut self.reply else {
            return;
        };
        let start = reply.text;
        let added = message.text.get(reply.text..).unwrap_or_default();
        let tools = tools_of(message);
        let last_tool = message.tool_calls.iter().rev();
        let last_tool = last_tool.clone().find(|tool| tool.parent_call_id.is_none());
        let tool = last_tool.filter(|_| tools > reply.tools);
        (reply.text, reply.tools) = (message.text.len(), tools);
        let text = |text: &str| (!text.is_empty()).then(|| ChatEvent::Text(text.to_owned()));
        let Some(tool) = tool else {
            events.extend(text(added));
            return;
        };
        let tool = ChatEvent::Tool(Activity::of(&tool.name));
        let (paragraph, in_code) = last_paragraph(&message.text);
        let end = paragraph.saturating_sub(start);
        if in_code && end == 0 {
            // Do not reset the speech filter in the middle of a code block.
            events.extend(text(added));
            return;
        }
        let (before, after) = added.split_at(if end == 0 { added.len() } else { end });
        events.extend(text(before));
        events.push(tool);
        events.extend(text(after));
    }
}

/// Byte offset of the last paragraph outside fenced code, and whether a fence is still open.
fn last_paragraph(text: &str) -> (usize, bool) {
    let (mut offset, mut paragraph, mut fence) = (0, 0, None);
    for line in text.split_inclusive('\n') {
        offset += line.len();
        let start = line.trim_start_matches([' ', '\t']);
        if let Some(open) = fence {
            if start.starts_with(open) {
                fence = None;
            }
        } else if line == "\n" && offset > 1 {
            paragraph = offset;
        } else {
            fence = ["```", "~~~"]
                .into_iter()
                .find(|mark| start.starts_with(mark));
        }
    }
    (paragraph, fence.is_some())
}

/// Tools the agent itself used, without those of its subagents.
fn tools_of(message: &ChatMessage) -> usize {
    let tools = message.tool_calls.iter();
    tools.filter(|tool| tool.parent_call_id.is_none()).count()
}

const fn is_working(chat: &ChatDetailDto) -> bool {
    !matches!(
        chat.summary.run_state,
        RemoteRunState::Idle | RemoteRunState::Error
    )
}

/// Why the last turn failed, if it did.
fn error_of(chat: &ChatDetailDto) -> Option<String> {
    (chat.summary.run_state == RemoteRunState::Error).then(|| {
        let error = chat.summary.last_error.clone();
        error.unwrap_or_else(|| String::from("Unknown error"))
    })
}

fn newest_message(chat: &ChatDetailDto) -> Option<u64> {
    chat.messages.last().map(|message| message.id)
}
