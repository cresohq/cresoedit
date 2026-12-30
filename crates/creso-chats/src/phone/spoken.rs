//! What the agent of a chat is told while a phone talks to it in a Live call.
//!
//! The note goes only into what the CLI gets, never into the chat, and only with the messages sent
//! during the call: a message typed later gets a normal answer again.

#[cfg(test)]
mod tests;

use std::path::Path;

use creso_agents::LocalSessionId;
use creso_remote::LiveStart;

use super::Phone;
use crate::agent_registry::AgentRegistry;
use crate::context::{ReadCx, Reads};

/// The chat a phone is in a call with.
#[derive(Debug)]
pub(super) struct Talk {
    pub(super) started: bool,
    workspace_id: String,
    chat_id: String,
    language: &'static str,
}

impl Talk {
    pub(super) fn new(start: &LiveStart) -> Option<Self> {
        let (workspace_id, chat_id) = start.chat()?;
        Some(Self {
            started: false,
            workspace_id: workspace_id.to_owned(),
            chat_id: chat_id.to_owned(),
            language: start.language_name(),
        })
    }

    fn note(&self) -> String {
        format!(
            "The user is in a voice call with you. They hear your reply and do not look at the \
             screen. Speech recognition wrote the message below, so expect wrong words. This note \
             is only for this reply: answer messages without it as usual.\n\
             - Answer in {}, in one to three short sentences that are easy to listen to.\n\
             - Before your first tool, say in one very short sentence what you will do. Between \
             tools, write nothing unless the user needs to know it now.\n\
             - Always end with what came out, also when you used tools.\n\
             - Put code, tables, commands, and longer details into code blocks or tables. They are \
             shown in the chat, not read out. Do not spell out paths or symbols in sentences.\n\
             - Do the work itself as thoroughly as always.",
            self.language
        )
    }
}

impl Phone {
    /// The note for the next message of the chat `local_id`, while a phone is in a call with it.
    pub(crate) fn call_note(
        project: &Path,
        local_id: LocalSessionId,
        cx: &ReadCx<'_>,
    ) -> Option<String> {
        let phone = Reads::<Self>::try_state(cx)?;
        let mut talks = phone
            .calls
            .values()
            .filter_map(|call| call.talk.as_ref())
            .filter(|talk| talk.started);
        let first = talks.next()?;
        let project = Reads::<AgentRegistry>::try_state(cx)?.workspace(project)?;
        let chat = project.session(local_id)?;
        std::iter::once(first)
            .chain(talks)
            .find(|talk| talk.chat_id == chat.chat_id && talk.workspace_id == project.workspace_id)
            .map(Talk::note)
    }
}
