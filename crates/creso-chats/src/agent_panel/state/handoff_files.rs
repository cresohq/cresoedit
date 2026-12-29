//! The files a chat already changed, told to the new agent session of a history handoff.

use std::collections::{BTreeMap, BTreeSet};

use creso_agents::{ChatMessage, HandoffFileChange};
use creso_history::ChatFileChange;

/// Characters of a turn's prompt quoted next to its number.
const PROMPT_EXCERPT_CHARS: usize = 40;

/// The changed-files list of the next history handoff.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum HandoffFiles {
    /// Not collected yet (or already sent).
    #[default]
    NotCollected,
    /// Being read from the local history; the handoff prompt waits at the front of the queue.
    Collecting,
    /// Collected and waiting for the handoff prompt to be sent.
    Ready(Vec<HandoffFileChange>),
}

/// How one turn is named in the list.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum TurnName {
    /// A turn of this chat: its number among the user prompts and the start of the prompt.
    Numbered(usize, String),
    /// A turn of this chat whose prompt is no longer in the transcript (rewound or trimmed).
    Earlier,
    /// A turn of another chat that changed the file at the same time.
    OtherChat,
}

impl TurnName {
    fn label(&self) -> String {
        match self {
            Self::Numbered(number, excerpt) => format!("turn {number} (\"{excerpt}\")"),
            Self::Earlier => String::from("an earlier turn"),
            Self::OtherChat => String::from("another chat"),
        }
    }
}

/// First line of `text`, cut to [`PROMPT_EXCERPT_CHARS`] characters with `…`.
fn excerpt(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or_default().trim();
    let mut chars = line.chars();
    let mut out: String = chars.by_ref().take(PROMPT_EXCERPT_CHARS).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out.replace('"', "'")
}

/// Names the turns that changed each file of `chat_id` for the handoff section. Turns are
/// numbered by their user prompt in `messages`, in the order the list comes from the history.
pub fn handoff_file_changes<'a>(
    changes: Vec<ChatFileChange>,
    chat_id: &str,
    messages: impl IntoIterator<Item = &'a ChatMessage>,
) -> Vec<HandoffFileChange> {
    let prompts: BTreeMap<u64, TurnName> = messages
        .into_iter()
        .filter(|message| message.is_turn_prompt())
        .enumerate()
        .map(|(index, message)| {
            let name = TurnName::Numbered(index.saturating_add(1), excerpt(&message.text));
            (message.id, name)
        })
        .collect();
    changes
        .into_iter()
        .map(|change| {
            let names: BTreeSet<TurnName> = change
                .turns
                .iter()
                .map(|turn| {
                    if turn.chat_id == chat_id {
                        prompts
                            .get(&turn.prompt_id)
                            .cloned()
                            .unwrap_or(TurnName::Earlier)
                    } else {
                        TurnName::OtherChat
                    }
                })
                .collect();
            HandoffFileChange {
                path: change.path,
                lines_added: change.lines_added,
                lines_removed: change.lines_removed,
                lines_incomplete: change.lines_incomplete,
                sources: names.iter().map(TurnName::label).collect(),
                unknown_source: change.unknown_source,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
