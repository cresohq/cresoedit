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
//!
//! A held state is large (the parsed text and its shaped lines), so only the rows near the visible
//! ones keep theirs ([`TimelineMarkdown::keep_near`]). Of a dropped row, the heights of its blocks
//! are remembered. When it comes back, it is parsed before it is drawn and gets those heights
//! ([`TimelineMarkdown::settle`]), so it is as tall as before from its first frame on and lays out
//! only the blocks in view.

use std::collections::HashMap;
use std::ops::Range;

use creso_agents::{ChatMessage, ChatMessageRole};
use creso_kit::base::text::{MAX_SYNC_FULL_REPLACE_BYTES, MeasuredBlocks};
use creso_kit::component::text::TextViewState;
use creso_kit::{App, AppContext as _, Entity, Window};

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
    /// The heights the blocks had before the row was dropped, until it is drawn again.
    measured: Option<MeasuredBlocks>,
}

struct HeldRow {
    key: RowKey,
    streaming: bool,
    parts: Vec<HeldPart>,
    /// The row was dropped, is held again, and was not drawn since.
    returning: bool,
}

/// What is left of a row that went too far from the visible ones.
struct DroppedRow {
    key: RowKey,
    blocks: Vec<(MarkdownPart, MeasuredBlocks)>,
}

/// The Markdown states of a timeline's rows, by message, and which message each row shows.
#[derive(Default)]
pub(in crate::agent_panel) struct TimelineMarkdown {
    by_message: HashMap<u64, HeldRow>,
    dropped: HashMap<u64, DroppedRow>,
    message_at_row: HashMap<usize, u64>,
    /// What changed in rows around the drawn ones, until the frame is drawn.
    waiting: Vec<RowUpdate>,
    /// The rows [`Self::keep_near`] last kept.
    kept: Range<usize>,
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
        rows: impl Iterator<Item = usize>,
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
                        self.forget(msg_id);
                    }
                }
            }
        }
    }

    /// Applies the update of the row `drawn` and lets those of other rows wait. Returns whether
    /// the caller has to run [`Self::apply_waiting`] after the frame.
    pub(super) fn apply_drawn(
        &mut self,
        drawn: usize,
        updates: Vec<RowUpdate>,
        cx: &mut App,
    ) -> bool {
        let was_waiting = !self.waiting.is_empty();
        let (now, later) = updates.into_iter().partition(|update| update.row == drawn);
        self.apply(now, cx);
        self.waiting.extend::<Vec<_>>(later);
        !was_waiting && !self.waiting.is_empty()
    }

    /// Whether an update of `row` waits for the end of the frame.
    pub(super) fn is_waiting(&self, row: usize) -> bool {
        self.waiting.iter().any(|update| update.row == row)
    }

    pub(super) fn apply_waiting(&mut self, cx: &mut App) {
        let updates = std::mem::take(&mut self.waiting);
        self.apply(updates, cx);
    }

    /// Forgets a message that is gone.
    fn forget(&mut self, msg_id: u64) {
        self.by_message.remove(&msg_id);
        self.dropped.remove(&msg_id);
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
            self.forget(previous);
        }
        let (mut old_parts, was_returning) = self
            .by_message
            .remove(&key.msg_id)
            .map_or_else(Default::default, |held| (held.parts, held.returning));
        let dropped = self.dropped.remove(&key.msg_id);
        let returning = was_returning || dropped.is_some();
        // Another text, or the same with other parts shown, has other heights.
        let mut blocks = dropped
            .filter(|dropped| dropped.key == key && !streaming)
            .map_or_else(Vec::new, |dropped| dropped.blocks);
        let parts = parts
            .into_iter()
            .map(|(part, text)| {
                let Some(position) = old_parts.iter().position(|held| held.part == part) else {
                    let state = cx.new(|cx| TextViewState::markdown(&text, cx));
                    let measured = (blocks.iter().position(|(measured, _)| *measured == part))
                        .map(|index| blocks.swap_remove(index).1);
                    return HeldPart {
                        part,
                        text,
                        state,
                        measured,
                    };
                };
                let mut held = old_parts.swap_remove(position);
                if held.text != text {
                    held.state.update(cx, |state, cx| state.set_text(&text, cx));
                    held.text = text;
                    held.measured = None;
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
                returning,
            },
        );
    }

    /// Readies `row` for drawing. A row that was dropped has its old height from here on: a parse
    /// still pending is finished, and its blocks get the heights they had. Any other row is left
    /// alone.
    pub(super) fn settle(&mut self, row: usize, cx: &mut App) {
        let Some(held) = (self.message_at_row.get(&row))
            .and_then(|msg_id| self.by_message.get_mut(msg_id))
            .filter(|held| held.returning)
        else {
            return;
        };
        held.returning = false;
        for part in &mut held.parts {
            let measured = part.measured.take();
            part.state.update(cx, |state, cx| {
                state.finish_parsing(cx);
                if let Some(measured) = measured {
                    state.set_measured_blocks(measured);
                }
            });
        }
    }

    /// Drops the states of all rows outside `near`, the rows close to the visible ones, except
    /// those with a selection or the focus. Costs a comparison while `near` stays the same.
    pub(super) fn keep_near(&mut self, near: Range<usize>, window: &Window, cx: &App) {
        if self.kept == near {
            return;
        }
        for (row, msg_id) in &self.message_at_row {
            if near.contains(row) {
                continue;
            }
            let in_use = |part: &HeldPart| {
                let state = part.state.read(cx);
                state.is_in_selection(cx) || state.focus_handle().is_focused(window)
            };
            // A row without held bodies is only a key.
            let droppable = (self.by_message.get(msg_id))
                .is_some_and(|held| !held.parts.is_empty() && !held.parts.iter().any(in_use));
            if !droppable {
                continue;
            }
            if let Some(held) = self.by_message.remove(msg_id) {
                let blocks = (held.parts.into_iter())
                    .map(|part| {
                        let measured = (part.measured)
                            .unwrap_or_else(|| part.state.read(cx).measured_blocks());
                        (part.part, measured)
                    })
                    .collect();
                let key = held.key;
                self.dropped.insert(*msg_id, DroppedRow { key, blocks });
            }
        }
        self.kept = near;
    }

    /// How many messages hold a state.
    #[cfg(test)]
    pub(super) fn held_messages(&self) -> usize {
        (self.by_message.values())
            .filter(|held| !held.parts.is_empty())
            .count()
    }

    /// Forgets the rows from `count` on, after messages were removed.
    pub(super) fn truncate(&mut self, count: usize) {
        self.waiting.retain(|update| update.row < count);
        let (by_message, dropped) = (&mut self.by_message, &mut self.dropped);
        self.message_at_row.retain(|row, msg_id| {
            let keep = *row < count;
            if !keep {
                by_message.remove(msg_id);
                dropped.remove(msg_id);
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
    /// its previous document on screen while the next one parses. So is a row coming back: the
    /// list still has its height, and [`Self::settle`] parses it before it is drawn.
    pub(super) fn row_ready(&self, row: usize, cx: &App) -> bool {
        self.message_at_row
            .get(&row)
            .and_then(|msg_id| self.by_message.get(msg_id))
            .is_none_or(|held| {
                held.streaming
                    || held.returning
                    || held
                        .parts
                        .iter()
                        .all(|held| !held.state.read(cx).is_parsing())
            })
    }
}

#[cfg(test)]
mod tests;
