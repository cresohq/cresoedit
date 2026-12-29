//! A rewind that runs where the files are, for a program on another computer.
//!
//! An editor rewinds the files of its own computer step by step and knows what is not saved in
//! its windows. A program elsewhere has neither, so it confirms what this computer found, and
//! everything else happens here.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use creso_agents::{CodexCheckpoint, LocalSessionId, RewindPlan, RewindPreview, RewindResult};
use creso_chats_client::protocol::{Answer, EditorAnswer, Question, RewoundPrompt};

use super::Asker;
use super::actions::{finish_rewind, session};
use super::commands::Now;
use crate::agent_registry::AgentRegistry;
use crate::context::{AsyncCx, Cx};
use crate::words::ChatError;

/// What a rewind takes back: the turns from a message on, in the folder of the chat.
#[derive(Clone)]
struct Turns {
    cwd: PathBuf,
    checkpoints: Vec<CodexCheckpoint>,
}

impl Turns {
    fn from(
        project: &Path,
        id: LocalSessionId,
        message: u64,
        cx: &Cx<'_>,
    ) -> Result<Self, ChatError> {
        let chat = session(project, id, cx).ok_or(ChatError::ChatNotOpen)?;
        if chat.rewinding || chat.run_state.is_busy() {
            return Err(ChatError::TurnRunning);
        }
        if !chat.hub_connected {
            return Err(ChatError::NotConnected);
        }
        let mut messages = chat.messages.iter();
        let gone = || ChatError::Message("This message cannot be rewound any more.".to_owned());
        let first = messages
            .find(|known| known.id == message && chat.can_rewind(known))
            .ok_or_else(gone)?;
        let later = messages.filter(|later| later.is_turn_prompt());
        let prompts = std::iter::once(first).chain(later);
        let checkpoints = prompts.map(|prompt| prompt.checkpoint.clone());
        Ok(Self {
            cwd: chat.cwd.clone(),
            checkpoints: checkpoints.collect::<Option<_>>().ok_or_else(gone)?,
        })
    }

    #[expect(clippy::future_not_send, reason = "runs on the thread of the logic")]
    async fn plan(self, unsaved: BTreeSet<PathBuf>, cx: &AsyncCx) -> io::Result<RewindPlan> {
        let plan = async move { RewindPlan::preview(&self.cwd, &self.checkpoints, &unsaved) };
        cx.background_executor().spawn(plan).await
    }
}

/// The files an editor here has open with changes that are not saved.
#[expect(clippy::future_not_send, reason = "runs on the thread of the logic")]
async fn unsaved(project: &Path, cx: &AsyncCx) -> BTreeSet<PathBuf> {
    let project = project.to_path_buf();
    let answer = cx.update(|cx| cx.ask_editor(Question::UnsavedFiles { project }));
    match answer.recv().await {
        Ok(EditorAnswer::UnsavedFiles(files)) => files,
        // No editor shows the project.
        _ => BTreeSet::new(),
    }
}

fn failed(error: &io::Error) -> ChatError {
    ChatError::Message(error.to_string())
}

/// Answers what a rewind to before `message` does to files.
pub(super) fn preview(
    asker: Asker,
    project: &Path,
    id: LocalSessionId,
    message: u64,
    cx: &Cx<'_>,
) -> Now {
    let turns = match Turns::from(project, id, message, cx) {
        Ok(turns) => turns,
        Err(error) => return Some(Err(error)),
    };
    let project = project.to_path_buf();
    cx.spawn(async move |cx| {
        let unsaved = unsaved(&project, cx).await;
        let plan = turns.plan(unsaved, cx).await;
        let answer = plan.map(|plan| Answer::RewindPreview(plan.summary()));
        cx.update(|cx| asker.answer(answer.map_err(|error| failed(&error)), cx));
    })
    .detach();
    None
}

/// Rewinds the chat and its files to before `message` if that does what the user `confirmed`.
pub(super) fn run(
    asker: Asker,
    project: &Path,
    id: LocalSessionId,
    message: u64,
    confirmed: RewindPreview,
    prompt: Option<RewoundPrompt>,
    cx: &mut Cx<'_>,
) -> Now {
    let turns = match Turns::from(project, id, message, cx) {
        Ok(turns) => turns,
        Err(error) => return Some(Err(error)),
    };
    AgentRegistry::begin_rewind(project, id, cx);
    let project = project.to_path_buf();
    cx.spawn(async move |cx| {
        let done = rewind(&project, id, turns, &confirmed, cx).await;
        cx.update(|cx| {
            let result = match done {
                Ok(Done::Rewound(result)) => result,
                other => {
                    finish_rewind(&project, id, None, None, cx);
                    let answer = other.map(|done| match done {
                        Done::Changed(preview) => Answer::RewindPreview(preview),
                        Done::Rewound(_) => Answer::Nothing,
                    });
                    asker.answer(answer, cx);
                    return;
                }
            };
            let prompt = prompt.map(|prompt| RewoundPrompt {
                // The user looks at the files first.
                send: prompt.send && result.late_conflicts.is_empty(),
                ..prompt
            });
            let sent = finish_rewind(&project, id, Some(message), prompt, cx);
            asker.answer_saved(&project, Answer::Rewound { result, sent }, cx);
        });
    })
    .detach();
    None
}

enum Done {
    Rewound(RewindResult),
    /// Files changed since the user confirmed, and nothing was done.
    Changed(RewindPreview),
}

#[expect(clippy::future_not_send, reason = "runs on the thread of the logic")]
async fn rewind(
    project: &Path,
    id: LocalSessionId,
    turns: Turns,
    confirmed: &RewindPreview,
    cx: &AsyncCx,
) -> Result<Done, ChatError> {
    let open = unsaved(project, cx).await;
    let plan = turns.plan(open, cx).await.map_err(|error| failed(&error))?;
    let preview = plan.summary();
    if preview != *confirmed {
        return Ok(Done::Changed(preview));
    }
    let agent = cx.update(|cx| AgentRegistry::rewind_session(id, plan, cx))?;
    let plan = agent.recv().await.map_err(|_| ChatError::CliExited)??;
    let open = unsaved(project, cx).await;
    let restored = cx
        .background_executor()
        .spawn(async move { plan.apply(&open) });
    Ok(Done::Rewound(restored.await))
}

#[cfg(test)]
mod tests;
