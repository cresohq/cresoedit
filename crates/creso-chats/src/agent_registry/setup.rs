//! Changes of CresoEdit's setup that an agent proposes, from its call to the result.
//!
//! The chat keeps the proposal, so that phones see it. An editor checks the changes, shows them in
//! a dialog, decides which answer came first, and applies them. A proposal stays open until it is
//! answered or the chat is stopped or closed: when the window with it closes, another one shows it,
//! at the latest the next one that opens. An agent waits only so long for its call. It then hears
//! that the proposal is still open, and gets the result with the next message.

use std::path::Path;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use async_channel::Receiver;
use creso_agents::creso_mcp::PROPOSAL_WAIT_SECS;
use creso_agents::creso_mcp::model::CallerIdentity;
use creso_agents::creso_mcp::setup::{all_rejected, outcomes_json};
use creso_agents::{LocalSessionId, ProviderId};
use creso_chats_client::protocol::{EditorAnswer, Question, SetupAnswer, SetupQuestion};
use creso_core::clock::unix_millis;
use creso_remote::{RespondReply, RespondSetupRequest, SetupProposalDto};
use futures_util::future::{Either, select};
use serde_json::Value;
use tracing::warn;

use super::AgentRegistry;
use crate::agent_panel::state::AgentSessionState;
use crate::agent_panel::state::setup::Signals;
use crate::clients::ClientId;
use crate::context::{AsyncCx, Cx, ReadCx};
use crate::words::ChatError;

/// How long a call waits for the user before the agent hears that the proposal is still open. An
/// agent that gave up on its call before that would never hear the result.
const fn answer_within(provider: ProviderId) -> Duration {
    let secs = match provider {
        // Codex gets the time limit of our MCP bridge, and Claude Code has practically none.
        ProviderId::Codex | ProviderId::Claude => PROPOSAL_WAIT_SECS.saturating_sub(60),
        // Waits ten minutes.
        ProviderId::Qwen => 9 * 60,
        // The MCP libraries give up after a minute unless the CLI says otherwise.
        ProviderId::Antigravity
        | ProviderId::Cursor
        | ProviderId::OpenCode
        | ProviderId::Pi
        | ProviderId::Copilot
        | ProviderId::Grok => 50,
    };
    Duration::from_secs(secs)
}

// Agents read all of these, so they stay English.
const NO_EDITOR: &str = "CresoEdit is not open, so nobody can confirm changes. Go on without them, \
    or ask the user to open CresoEdit.";
const NO_WINDOW: &str = "No CresoEdit window is open.";
const NO_CHAT: &str = "This chat is not open any more.";
const ALREADY: &str = "This chat already has a proposal waiting for the user. Its result comes to \
    you: do not propose the changes again.";
const STILL_OPEN: &str = "The proposal is still open in CresoEdit: the user has not answered it \
    yet. It stays open, and you get the result with the user's next message. Do not propose the \
    changes again and do not wait for them.";
const STOPPED: &str = "The chat was stopped or closed before the user answered. Nothing was \
    applied.";
const LOST: &str = "CresoEdit closed while it applied the changes the user had confirmed. Some may \
    be applied: check with `get_settings`.";

/// Counts calls and dialogs.
fn next_number() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed)
}

/// What the agent reads.
type Outcome = Result<String, String>;

/// One call of an agent.
struct Proposal {
    caller: CallerIdentity,
    arguments: Value,
    call: u64,
}

impl AgentRegistry {
    /// Shows the user the changes `arguments` that the agent of `caller` proposes. `answer` gets
    /// what the agent reads.
    pub(crate) fn propose_setup(
        caller: CallerIdentity,
        arguments: Value,
        answer: impl FnOnce(Outcome) + 'static,
        cx: &mut Cx<'_>,
    ) {
        let proposal = Proposal {
            caller,
            arguments,
            call: next_number(),
        };
        let begun = proposal.with_chat(cx, |chat| {
            let signals = chat.setup.begin(proposal.call)?;
            Some((signals, answer_within(chat.provider)))
        });
        let (signals, wait) = match begun {
            Some(Some(begun)) => begun,
            Some(None) => return answer(Err(ALREADY.to_owned())),
            None => return answer(Err(NO_CHAT.to_owned())),
        };
        cx.spawn(async move |cx| {
            let timer = pin!(cx.background_executor().timer(wait));
            let result = pin!(proposal.result(&signals, cx));
            let (result, answer) = match select(result, timer).await {
                Either::Left((result, _)) => (result, Some(answer)),
                Either::Right(((), result)) => {
                    answer(Ok(STILL_OPEN.to_owned()));
                    cx.update(|cx| {
                        proposal.with_chat(cx, |chat| chat.setup.is_late(proposal.call));
                        proposal.save(cx);
                    });
                    (result.await, None)
                }
            };
            cx.update(|cx| proposal.finish(result, answer, cx));
        })
        .detach();
    }

    /// A window may be there for the proposals that have none.
    pub(crate) fn look_for_window(cx: &ReadCx<'_>) {
        let registry = cx.try_global::<Self>();
        let projects = registry.into_iter().flat_map(|r| r.workspaces.values());
        for chat in projects.flat_map(|project| &project.sessions) {
            chat.setup.look();
        }
    }

    /// Takes a proposal back that nobody answered: the chat was stopped.
    pub(super) fn close_setup(project: &Path, local_id: LocalSessionId, cx: &mut Cx<'_>) {
        Self::with_session_mut(project, local_id, cx, |chat| chat.setup.stop());
    }

    /// A phone answers a proposal. It hears whether its answer counted.
    pub(super) fn answer_remote_setup(
        project: &Path,
        chat_id: &str,
        answer: RespondSetupRequest,
        reply: Option<RespondReply>,
        cx: &mut Cx<'_>,
    ) {
        let taken = Self::pass_on_answer(project, chat_id, answer, cx);
        let chat_id = chat_id.to_owned();
        cx.spawn(async move |_| {
            let result = match taken {
                Ok(None) => Ok(()),
                Ok(Some(taken)) => match taken.recv().await {
                    Ok(EditorAnswer::Setup(SetupAnswer::Taken(result))) => result,
                    _ => Err(ChatError::SetupNeedsEditor),
                },
                Err(err) => Err(err),
            };
            if let Err(err) = &result {
                warn!(%err, chat_id, "Remote answer refused");
            }
            if let Some(reply) = reply {
                reply.respond(result.map_err(|err| err.text()));
            }
        })
        .detach();
    }

    /// The editor that shows the proposal decides; its answer follows. `None`: it is done.
    fn pass_on_answer(
        project: &Path,
        chat_id: &str,
        answer: RespondSetupRequest,
        cx: &mut Cx<'_>,
    ) -> Result<Option<Receiver<EditorAnswer>>, ChatError> {
        let id =
            Self::find_local_id_by_chat_id(project, chat_id, cx).ok_or(ChatError::ChatNotOpen)?;
        let editor = Self::with_session_mut(project, id, cx, |chat| {
            let (proposal, editor) = chat.setup.waits_in()?;
            (proposal.request_id == answer.request_id).then_some(editor)
        });
        let editor = editor.flatten().ok_or(ChatError::AlreadyAnswered)?;
        let Some(editor) = editor else {
            if answer.accepted {
                return Err(ChatError::SetupNeedsEditor);
            }
            Self::with_session_mut(project, id, cx, |chat| chat.setup.reject());
            return Ok(None);
        };
        let checked = answer.accepted.then_some(answer.checked);
        let question = Question::Setup {
            id: answer.request_id,
            ask: SetupQuestion::Answer(checked),
        };
        Ok(Some(cx.ask_this_editor(editor, question)))
    }
}

impl Proposal {
    fn with_chat<R>(
        &self,
        cx: &mut Cx<'_>,
        action: impl FnOnce(&mut AgentSessionState) -> R,
    ) -> Option<R> {
        let id = self.chat(cx)?;
        AgentRegistry::with_session_mut(&self.caller.project_root, id, cx, action)
    }

    /// Its ID changes when the agent starts again.
    fn chat(&self, cx: &Cx<'_>) -> Option<LocalSessionId> {
        let registry = cx.try_global::<AgentRegistry>()?;
        let project = registry.workspace(&self.caller.project_root)?;
        let chat = project.session_by_chat_id(&self.caller.chat_id)?;
        Some(chat.local_id)
    }

    fn save(&self, cx: &mut Cx<'_>) {
        if let Some(id) = self.chat(cx) {
            AgentRegistry::persist_live_session(&self.caller.project_root, id, cx);
        }
    }

    /// Waits until the user answered and the changes are applied.
    #[expect(clippy::future_not_send, reason = "runs on the thread of the logic")]
    async fn result(&self, signals: &Signals, cx: &AsyncCx) -> Outcome {
        let mut was_shown = false;
        let (editor, id) = loop {
            // A new name each time: a phone may still show the proposal as it was before.
            let id = format!("setup-{}-{}", unix_millis(), next_number());
            let show = SetupQuestion::Show {
                caller: self.caller.clone(),
                arguments: self.arguments.clone(),
            };
            let asked = cx.update(|cx| {
                let editor = cx.editor_with_window(&self.caller.project_root)?;
                Some((editor, ask(editor, &id, show, cx)))
            });
            let shown = match asked {
                Some((editor, answer)) => answered(&answer).await.map(|answer| (editor, answer)),
                None => None,
            };
            match shown {
                Some((_, SetupAnswer::Refused(why))) => return Err(why),
                Some((editor, SetupAnswer::Shown(proposal))) => {
                    was_shown = true;
                    match self.decision(signals, editor, &id, proposal, cx).await {
                        Decision::Answered => break (editor, id),
                        Decision::Rejected(result) => return result,
                        // Perhaps another window is there.
                        Decision::WindowClosed => continue,
                    }
                }
                _ if was_shown => {}
                Some(_) => return Err(NO_WINDOW.to_owned()),
                None => {
                    let any = cx.update(|cx| crate::editors::ReadEditors::has_editor(cx));
                    let why = if any { NO_WINDOW } else { NO_EDITOR };
                    return Err(why.to_owned());
                }
            }
            let stops = pin!(signals.goes_on.recv());
            let look = pin!(signals.look.recv());
            if let Either::Left(_) = select(stops, look).await {
                return Err(STOPPED.to_owned());
            }
            if let Some(result) = self.rejected_without_window(cx) {
                return result;
            }
        };
        let result = cx.update(|cx| ask(editor, &id, SetupQuestion::Result, cx));
        match answered(&result).await {
            Some(SetupAnswer::Result(result)) => result,
            _ => Err(LOST.to_owned()),
        }
    }

    /// Waits for the user, who sees `proposal` in `editor`.
    #[expect(clippy::future_not_send, reason = "runs on the thread of the logic")]
    async fn decision(
        &self,
        signals: &Signals,
        editor: ClientId,
        id: &str,
        proposal: Arc<SetupProposalDto>,
        cx: &AsyncCx,
    ) -> Decision {
        let count = proposal.changes.len();
        let asked = cx.update(|cx| {
            let shown = self.with_chat(cx, |chat| chat.setup.shown(self.call, proposal, editor));
            if shown == Some(false) {
                // A phone was faster than the new window.
                drop(ask(editor, id, SetupQuestion::Close, cx));
                return None;
            }
            Some(ask(editor, id, SetupQuestion::Decision, cx))
        });
        let Some(asked) = asked else {
            return Decision::Rejected(Ok(rejected(count)));
        };
        let decided = pin!(answered(&asked));
        let stops = pin!(signals.goes_on.recv());
        let decided = match select(stops, decided).await {
            Either::Left((_, decided)) => {
                cx.update(|cx| drop(ask(editor, id, SetupQuestion::Close, cx)));
                // The user may have been faster.
                match decided.await {
                    Some(SetupAnswer::Decided) => Some(SetupAnswer::Decided),
                    _ => Some(SetupAnswer::Closed),
                }
            }
            Either::Right((decided, _)) => decided,
        };
        match decided {
            Some(SetupAnswer::Decided) => {
                cx.update(|cx| {
                    let late = self.with_chat(cx, |chat| chat.setup.decided(self.call, id));
                    if late == Some(true) {
                        self.save(cx);
                    }
                });
                Decision::Answered
            }
            Some(SetupAnswer::Closed) => Decision::Rejected(Err(STOPPED.to_owned())),
            _ => {
                cx.update(|cx| self.with_chat(cx, |chat| chat.setup.window_closed(self.call)));
                Decision::WindowClosed
            }
        }
    }

    /// The result when a phone rejected the proposal while no window showed it.
    fn rejected_without_window(&self, cx: &AsyncCx) -> Option<Outcome> {
        let count = cx.update(|cx| self.with_chat(cx, |chat| chat.setup.is_rejected(self.call)));
        let changes = self.arguments.get("changes").and_then(Value::as_array);
        (count == Some(true)).then(|| Ok(rejected(changes.map_or(0, Vec::len))))
    }

    /// Gives the agent the result: now if it still waits, or else with its next message.
    fn finish(&self, result: Outcome, answer: Option<impl FnOnce(Outcome)>, cx: &mut Cx<'_>) {
        let text = match &result {
            Ok(text) | Err(text) => text.clone(),
        };
        let waits = answer.is_some();
        if let Some(answer) = answer {
            answer(result);
        }
        let later = self.with_chat(cx, |chat| {
            let hears_now = waits && chat.run_state.is_busy();
            chat.setup.finish(self.call, &text, hears_now)
        });
        if later == Some(true) {
            self.save(cx);
        }
    }
}

enum Decision {
    /// The editor carries the answer out.
    Answered,
    /// The proposal is over, with this result.
    Rejected(Outcome),
    WindowClosed,
}

fn rejected(count: usize) -> String {
    outcomes_json(&all_rejected(count)).to_string()
}

fn ask(editor: ClientId, id: &str, ask: SetupQuestion, cx: &mut Cx<'_>) -> Receiver<EditorAnswer> {
    let id = id.to_owned();
    cx.ask_this_editor(editor, Question::Setup { id, ask })
}

/// `None` when the editor is gone.
async fn answered(answer: &Receiver<EditorAnswer>) -> Option<SetupAnswer> {
    match answer.recv().await {
        Ok(EditorAnswer::Setup(answer)) => Some(answer),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
