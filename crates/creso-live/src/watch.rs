//! Follows the chats of every project during a call: requests that wait for the user, and the
//! end of the turns the call started.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use creso_agents::{ChatMessageRole, PermissionOptionKind};
use creso_remote::{
    ChatDetailDto, LiveAnswer, LiveRequest, LiveWatchedChat, RemoteBridge, RemoteCommand,
    RemoteRunState, WorkspaceOverviewDto,
};

use crate::risk::{AnswerBy, answer_by, option_of};

/// How long a chat may take to start its turn after it got a message.
const START_LIMIT: Duration = Duration::from_secs(60);
/// Longest detail of a request sent to the phone, in characters.
const LONGEST_DETAIL: usize = 2000;
/// Longest final message handed to the agent of the call, in characters.
const LONGEST_RESULT: usize = 3000;

/// Something the user should hear about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Notice {
    /// A chat waits for the user.
    Request(LiveRequest),
    /// The request with this ID no longer waits.
    Gone(String),
    /// A turn the call started is over.
    Ended {
        project: String,
        chat: String,
        error: Option<String>,
        last: String,
    },
}

/// A chat that got a message from the call.
#[derive(Debug)]
pub(crate) struct Turn {
    since: Instant,
    /// Newest message when the message was sent.
    after: Option<u64>,
    /// Error of the turn before, which the chat shows until the new one starts.
    old_error: Option<String>,
    started: bool,
    /// It was sent in an earlier call, so its project may not be open now.
    is_earlier: bool,
}

/// What is known about the chats.
#[derive(Debug, Default)]
pub(crate) struct Watch {
    /// Whether the requests that waited before the call are known.
    primed: bool,
    /// Waiting requests by ID, and whether the call knows them.
    requests: BTreeMap<String, bool>,
    /// Turns by workspace and chat.
    turns: BTreeMap<(String, String), Turn>,
}

impl Watch {
    /// A message is about to be sent to a chat, whose end of turn the user should hear about.
    /// `chat` is its state so far, if it is not new. Returns the turn followed until now.
    pub(crate) fn expect(
        &mut self,
        workspace_id: &str,
        chat_id: &str,
        chat: Option<&ChatDetailDto>,
    ) -> Option<Turn> {
        self.turns.insert(
            (workspace_id.to_owned(), chat_id.to_owned()),
            Turn {
                since: Instant::now(),
                after: chat.and_then(newest_message),
                old_error: chat.and_then(error_of),
                started: false,
                is_earlier: false,
            },
        )
    }

    /// The message did not reach the chat: goes on with the `earlier` turn, if there was one.
    pub(crate) fn take_back(&mut self, workspace_id: &str, chat_id: &str, earlier: Option<Turn>) {
        let key = (workspace_id.to_owned(), chat_id.to_owned());
        if let Some(earlier) = earlier {
            self.turns.insert(key, earlier);
        } else {
            self.turns.remove(&key);
        }
    }

    /// The chats whose end the user has not heard about, for going on with [`Self::follow`] in a
    /// later call.
    pub(crate) fn followed(&self) -> Vec<LiveWatchedChat> {
        self.turns
            .iter()
            .map(|((workspace_id, chat_id), turn)| LiveWatchedChat {
                workspace_id: workspace_id.clone(),
                chat_id: chat_id.clone(),
                after: turn.after,
                old_error: turn.old_error.clone(),
                started: turn.started,
            })
            .collect()
    }

    /// Goes on with chats of an earlier call. What ended meanwhile is told at once.
    pub(crate) fn follow(&mut self, chats: Vec<LiveWatchedChat>) {
        for chat in chats {
            let turn = Turn {
                since: Instant::now(),
                after: chat.after,
                old_error: chat.old_error,
                started: chat.started,
                is_earlier: true,
            };
            self.turns.insert((chat.workspace_id, chat.chat_id), turn);
        }
    }

    /// The request a chat waits with, for asking about it now.
    pub(crate) fn request(
        &mut self,
        bridge: &RemoteBridge,
        workspace_id: &str,
        chat_id: &str,
    ) -> Option<LiveRequest> {
        let request = waiting_request(bridge, workspace_id, chat_id)?;
        self.requests.insert(request.id.clone(), true);
        Some(request)
    }

    /// Looks at the current state of all chats.
    pub(crate) fn poll(&mut self, bridge: &RemoteBridge) -> Vec<Notice> {
        let mut notices = Vec::new();
        self.poll_requests(bridge, &mut notices);
        self.poll_turns(bridge, &mut notices);
        notices
    }

    fn poll_requests(&mut self, bridge: &RemoteBridge, notices: &mut Vec<Notice>) {
        let mut waiting = BTreeMap::new();
        for workspace in bridge.list_workspaces() {
            if workspace.approval_count == 0 {
                continue;
            }
            let Some(chats) = bridge.workspace_chats(&workspace.id) else {
                continue;
            };
            for chat in chats.active {
                if (chat.has_pending_permission || chat.has_pending_plan)
                    && let Some(request) = waiting_request(bridge, &workspace.id, &chat.chat_id)
                {
                    waiting.insert(request.id.clone(), request);
                }
            }
        }
        self.requests.retain(|id, told| {
            let still = waiting.contains_key(id);
            if !still && *told {
                notices.push(Notice::Gone(id.clone()));
            }
            still
        });
        for (id, request) in waiting {
            self.requests.entry(id).or_insert_with(|| {
                // What waited before the call is told only when the user asks for it.
                if self.primed {
                    notices.push(Notice::Request(request));
                }
                self.primed
            });
        }
        self.primed = true;
    }

    fn poll_turns(&mut self, bridge: &RemoteBridge, notices: &mut Vec<Notice>) {
        self.turns.retain(|(workspace_id, chat_id), turn| {
            let Some(chat) = bridge.active_chat_detail(workspace_id, chat_id) else {
                if turn.is_earlier && overview(bridge, workspace_id).is_none() {
                    return true;
                }
                // A chat that was just started shows up a moment later.
                return !turn.started && turn.since.elapsed() < START_LIMIT;
            };
            let state = chat.summary.run_state;
            let last = last_reply(&chat, turn.after);
            let busy = !matches!(state, RemoteRunState::Idle | RemoteRunState::Error)
                || !chat.queued_prompts.is_empty();
            if busy {
                turn.started = true;
                return true;
            }
            let error = error_of(&chat);
            let nothing_new = last.is_none() && (error.is_none() || error == turn.old_error);
            if !turn.started && nothing_new {
                if turn.since.elapsed() < START_LIMIT {
                    return true;
                }
                if error.is_none() {
                    return false;
                }
            }
            notices.push(Notice::Ended {
                project: project_name(bridge, workspace_id),
                chat: chat.summary.title,
                error,
                last: shorten(&last.unwrap_or_default(), LONGEST_RESULT),
            });
            false
        });
    }
}

/// Why the last turn of a chat failed, if it did.
fn error_of(chat: &ChatDetailDto) -> Option<String> {
    (chat.summary.run_state == RemoteRunState::Error).then(|| {
        let error = chat.summary.last_error.clone();
        error.unwrap_or_else(|| String::from("unknown error"))
    })
}

/// ID of the newest message of a chat.
fn newest_message(chat: &ChatDetailDto) -> Option<u64> {
    chat.messages.iter().map(|message| message.id).max()
}

/// The newest reply of the agent after the message `after`.
fn last_reply(chat: &ChatDetailDto, after: Option<u64>) -> Option<String> {
    chat.messages
        .iter()
        .rev()
        .take_while(|message| after.is_none_or(|after| message.id > after))
        .find(|message| {
            message.role == ChatMessageRole::Assistant && !message.text.trim().is_empty()
        })
        .map(|message| message.text.trim().to_owned())
}

/// `text` with at most `longest` characters, keeping its end: that is where results are.
pub(crate) fn shorten(text: &str, longest: usize) -> String {
    let count = text.chars().count();
    if count <= longest {
        return text.to_owned();
    }
    let end: String = text.chars().skip(count - longest).collect();
    format!("… {end}")
}

fn overview(bridge: &RemoteBridge, workspace_id: &str) -> Option<WorkspaceOverviewDto> {
    bridge
        .list_workspaces()
        .into_iter()
        .find(|workspace| workspace.id == workspace_id)
}

fn project_name(bridge: &RemoteBridge, workspace_id: &str) -> String {
    overview(bridge, workspace_id).map_or_else(String::new, |workspace| workspace.name)
}

/// The request a chat waits with, and how it may be answered.
pub(crate) fn waiting_request(
    bridge: &RemoteBridge,
    workspace_id: &str,
    chat_id: &str,
) -> Option<LiveRequest> {
    let chat = bridge.active_chat_detail(workspace_id, chat_id)?;
    let workspace = overview(bridge, workspace_id)?;
    let allowed = bridge.allow_approvals();
    let mut request = LiveRequest {
        id: String::new(),
        workspace_id: workspace_id.to_owned(),
        chat_id: chat_id.to_owned(),
        request_id: String::new(),
        project: workspace.name,
        chat: chat.summary.title,
        plan: false,
        command: false,
        title: String::new(),
        detail: String::new(),
        answer: if allowed {
            LiveAnswer::Tap
        } else {
            LiveAnswer::Computer
        },
        allow_option: None,
        reject_option: None,
    };
    let mut by_voice;
    if let Some(permission) = chat.pending_permission {
        let by = answer_by(&permission, std::path::Path::new(&workspace.path));
        let option = |kind| option_of(&permission, kind).map(ToOwned::to_owned);
        by_voice = by == AnswerBy::Voice;
        request.allow_option = option(PermissionOptionKind::AllowOnce);
        request.reject_option = option(PermissionOptionKind::RejectOnce);
        request.command = permission.command.is_some();
        request.detail = permission.command.unwrap_or_else(|| {
            permission.file_path.map_or(permission.detail, |path| {
                path.to_string_lossy().into_owned()
            })
        });
        request.title = permission.title;
        request.request_id = permission.request_id;
    } else {
        let plan = chat.pending_plan?;
        let title = plan.name.filter(|name| !name.trim().is_empty());
        let overview = plan.overview.filter(|text| !text.trim().is_empty());
        request.plan = true;
        // Without a word about what the plan is, nobody can say yes to it.
        by_voice = title.is_some() || overview.is_some();
        request.title = title.unwrap_or_else(|| String::from("Plan"));
        request.detail = overview.unwrap_or_default();
        request.request_id = plan.request_id;
    }
    if request.detail.chars().count() > LONGEST_DETAIL {
        request.detail = request.detail.chars().take(LONGEST_DETAIL).collect();
        request.detail.push('…');
        // Nobody can allow what is not shown in full. The plan can be opened on the phone.
        if !request.plan {
            by_voice = false;
            request.answer = LiveAnswer::Computer;
        }
    }
    if allowed && by_voice {
        request.answer = LiveAnswer::Voice;
    }
    request.id = format!("{workspace_id}/{chat_id}/{}", request.request_id);
    Some(request)
}

/// Passes on a spoken answer, but only when exactly this request still waits and may still be
/// answered by voice.
pub(crate) fn answer(bridge: &RemoteBridge, asked: &LiveRequest, accepted: bool) -> bool {
    let current = waiting_request(bridge, &asked.workspace_id, &asked.chat_id);
    if asked.answer != LiveAnswer::Voice || current.as_ref() != Some(asked) {
        return false;
    }
    let LiveRequest {
        workspace_id,
        chat_id,
        request_id,
        plan,
        allow_option,
        reject_option,
        ..
    } = asked.clone();
    let command = if plan {
        RemoteCommand::RespondPlan {
            workspace_id,
            chat_id,
            request_id,
            accepted,
            reason: None,
            reply: None,
        }
    } else {
        let option_id = if accepted {
            let Some(option) = allow_option else {
                return false;
            };
            option
        } else {
            // An empty option rejects as well.
            reject_option.unwrap_or_default()
        };
        RemoteCommand::RespondPermission {
            workspace_id,
            chat_id,
            request_id,
            option_id,
            reply: None,
        }
    };
    bridge.send_command(command).is_ok()
}
