//! Markdown states the timeline holds for rows whose first layout would measure short.
//!
//! A `TextView::markdown` keeps its state only while its row is drawn, and parses Markdown over
//! [`MAX_SYNC_FULL_REPLACE_BYTES`] on the background executor, so a long answer drawn for the
//! first time lays out without its body. The list stored that height and scrolled by it: a fast
//! scroll up crossed such a row within a frame and landed near the start of the chat.
//!
//! The timeline holds the states of those bodies itself (and of a streaming message, so it does
//! not change states when it grows past the limit). A body is parsed once, not again each time
//! it scrolls back in. The rows just above the drawn ones are prepared too, so their parse
//! usually lands before they come into view, and a row whose body is still parsing is reported
//! as not ready, which keeps its height provisional in the list. Short finished bodies keep the
//! element's own state: they are parsed in the frame that draws them.

use std::collections::HashMap;
use std::ops::Range;

use creso_agents::{ChatMessage, ChatMessageRole};
use gpui_kit::base::text::MAX_SYNC_FULL_REPLACE_BYTES;
use gpui_kit::component::text::TextViewState;
use gpui_kit::{App, AppContext as _, Entity};

use super::super::markdown::linkify_markdown_urls;
use super::super::user_markdown::{UserBodyDisplay, user_body_display};
use crate::agent_panel::inline_attachments::{
    MessageBlock, layout_message_with_inline_attachments,
};

/// A Markdown body of a chat message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::agent_panel) enum MarkdownPart {
    /// The body block at this index (see `layout_message_with_inline_attachments`).
    Body(usize),
    /// The expanded thinking block.
    Thinking,
}

/// Held states of one message, by part.
pub(in crate::agent_panel) type HeldStates = Vec<(MarkdownPart, Entity<TextViewState>)>;

/// What decides a message's Markdown parts; while it stays the same and the message is not
/// streaming, the parts are not looked at again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RowKey {
    msg_id: u64,
    text_len: usize,
    chip_count: usize,
    thinking_len: Option<usize>,
    editing: bool,
}

impl RowKey {
    const fn new(msg: &ChatMessage, thinking_expanded: bool, editing: bool) -> Self {
        Self {
            msg_id: msg.id,
            text_len: msg.text.len(),
            chip_count: msg.context_chips.len(),
            thinking_len: if thinking_expanded {
                Some(msg.thinking.len())
            } else {
                None
            },
            editing,
        }
    }
}

/// Whether the timeline holds the state of a body of `len` bytes: when its first layout would
/// wait for a background parse, or while its message streams (so the body keeps one state as it
/// grows past the limit).
const fn holds_state(len: usize, streaming: bool) -> bool {
    streaming || len > MAX_SYNC_FULL_REPLACE_BYTES
}

/// The Markdown bodies of `msg` whose state the timeline holds, with the text each renders: the
/// body blocks as `render_message_body` shows them (with linkified URLs, without the blocks an
/// own message shows as typed text) and the thinking block while it is expanded. A message
/// being edited shows the edit box instead of its body.
fn held_parts(
    msg: &ChatMessage,
    thinking_expanded: bool,
    editing: bool,
) -> Vec<(MarkdownPart, String)> {
    let streaming = msg.is_streaming;
    let mut parts = Vec::new();
    if thinking_expanded && !msg.thinking.is_empty() && holds_state(msg.thinking.len(), streaming) {
        parts.push((MarkdownPart::Thinking, msg.thinking.clone()));
    }
    if editing {
        return parts;
    }
    let is_user = msg.role == ChatMessageRole::User;
    let (_, blocks) = layout_message_with_inline_attachments(&msg.text, &msg.context_chips);
    for (index, block) in blocks.into_iter().enumerate() {
        let MessageBlock::Markdown(md) = block else {
            continue;
        };
        if is_user && user_body_display(md) == UserBodyDisplay::Raw {
            continue;
        }
        // Linkifying less than quadruples a text, so shorter sources stay under the limit.
        if streaming || md.len() > MAX_SYNC_FULL_REPLACE_BYTES / 4 {
            let text = linkify_markdown_urls(md);
            if holds_state(text.len(), streaming) {
                parts.push((MarkdownPart::Body(index), text));
            }
        }
    }
    parts
}

struct HeldPart {
    part: MarkdownPart,
    text: String,
    state: Entity<TextViewState>,
}

struct HeldRow {
    key: RowKey,
    streaming: bool,
    parts: Vec<HeldPart>,
}

/// The Markdown states of a timeline's rows, by message, and which message each row shows.
#[derive(Default)]
pub(in crate::agent_panel) struct TimelineMarkdown {
    by_message: HashMap<u64, HeldRow>,
    message_at_row: HashMap<usize, u64>,
}

/// A row's message and how the row shows it.
pub(super) struct RowMessage<'a> {
    pub(super) msg: &'a ChatMessage,
    pub(super) thinking_expanded: bool,
    pub(super) editing: bool,
}

/// What [`TimelineMarkdown::apply`] changes for a row: the bodies its message holds now, or
/// `None` when the row shows no message any more.
pub(super) struct RowUpdate {
    row: usize,
    message: Option<MessageUpdate>,
}

/// The held bodies a message has now.
struct MessageUpdate {
    key: RowKey,
    streaming: bool,
    parts: Vec<(MarkdownPart, String)>,
}

impl TimelineMarkdown {
    /// What changed in `rows` since they were last prepared, read with the panel borrowed;
    /// `message_at` gives the message a row shows. Unchanged finished messages cost a comparison.
    pub(super) fn updates<'a>(
        &self,
        rows: Range<usize>,
        message_at: impl Fn(usize) -> Option<RowMessage<'a>>,
    ) -> Vec<RowUpdate> {
        rows.filter_map(|row| {
            let Some(shown) = message_at(row) else {
                return self
                    .message_at_row
                    .contains_key(&row)
                    .then_some(RowUpdate { row, message: None });
            };
            let RowMessage {
                msg,
                thinking_expanded,
                editing,
            } = shown;
            let key = RowKey::new(msg, thinking_expanded, editing);
            let streaming = msg.is_streaming;
            if self.is_current(row, key, streaming) {
                return None;
            }
            let parts = held_parts(msg, thinking_expanded, editing);
            Some(RowUpdate {
                row,
                message: Some(MessageUpdate {
                    key,
                    streaming,
                    parts,
                }),
            })
        })
        .collect()
    }

    /// Applies [`Self::updates`]: new bodies get a state (a long one starts its background parse
    /// here), changed ones get their new text, and bodies no longer held drop their state.
    pub(super) fn apply(&mut self, updates: Vec<RowUpdate>, cx: &mut App) {
        for RowUpdate { row, message } in updates {
            match message {
                Some(update) => self.sync_row(row, update, cx),
                None => {
                    if let Some(msg_id) = self.message_at_row.remove(&row) {
                        self.by_message.remove(&msg_id);
                    }
                }
            }
        }
    }

    /// Whether `row` already holds what `key` describes, so it needs no update.
    fn is_current(&self, row: usize, key: RowKey, streaming: bool) -> bool {
        !streaming
            && self.message_at_row.get(&row) == Some(&key.msg_id)
            && self
                .by_message
                .get(&key.msg_id)
                .is_some_and(|held| held.key == key && !held.streaming)
    }

    fn sync_row(&mut self, row: usize, update: MessageUpdate, cx: &mut App) {
        let MessageUpdate {
            key,
            streaming,
            parts,
        } = update;
        if let Some(previous) = self.message_at_row.insert(row, key.msg_id)
            && previous != key.msg_id
        {
            self.by_message.remove(&previous);
        }
        let mut old_parts = self
            .by_message
            .remove(&key.msg_id)
            .map_or_else(Vec::new, |held| held.parts);
        let parts = parts
            .into_iter()
            .map(|(part, text)| {
                let Some(position) = old_parts.iter().position(|held| held.part == part) else {
                    let state = cx.new(|cx| TextViewState::markdown(&text, cx));
                    return HeldPart { part, text, state };
                };
                let mut held = old_parts.swap_remove(position);
                if held.text != text {
                    held.state.update(cx, |state, cx| state.set_text(&text, cx));
                    held.text = text;
                }
                held
            })
            .collect();
        self.by_message.insert(
            key.msg_id,
            HeldRow {
                key,
                streaming,
                parts,
            },
        );
    }

    /// Forgets the rows from `count` on, after messages were removed.
    pub(super) fn truncate(&mut self, count: usize) {
        let by_message = &mut self.by_message;
        self.message_at_row.retain(|row, msg_id| {
            let keep = *row < count;
            if !keep {
                by_message.remove(msg_id);
            }
            keep
        });
    }

    /// The held states of the message `msg_id`, for drawing its row.
    pub(in crate::agent_panel) fn states(&self, msg_id: u64) -> HeldStates {
        self.by_message.get(&msg_id).map_or_else(Vec::new, |held| {
            held.parts
                .iter()
                .map(|held| (held.part, held.state.clone()))
                .collect()
        })
    }

    /// Whether `row` has its final height: none of its held bodies waits for a background parse.
    /// A streaming row is always ready: it is at the bottom, drawn every frame, and keeps
    /// its previous document on screen while the next one parses.
    pub(super) fn row_ready(&self, row: usize, cx: &App) -> bool {
        self.message_at_row
            .get(&row)
            .and_then(|msg_id| self.by_message.get(msg_id))
            .is_none_or(|held| {
                held.streaming
                    || held
                        .parts
                        .iter()
                        .all(|held| !held.state.read(cx).is_parsing())
            })
    }
}

#[cfg(test)]
mod tests;
