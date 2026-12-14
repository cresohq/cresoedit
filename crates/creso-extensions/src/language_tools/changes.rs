//! Edits of one document waiting for the next `changed` message, and the messages built from
//! them off the UI thread.

use std::ops::Range;

use creso_core::Rope;
use creso_extension_api::language::{Change, ChangedParams, Excerpt, TextScope};

use crate::editors::TextDelta;

/// Most edits in one message; more are sent as one replacement of the whole text.
const MAX_EDITS: usize = 1024;
/// Most inserted bytes in one message before full-text tools get the whole text instead.
const MAX_INSERTED: usize = 512 * 1024;
/// Largest text sent to full-text tools.
pub const MAX_FULL_TEXT: usize = 2 * 1024 * 1024;
/// Largest visible excerpt.
const MAX_EXCERPT: usize = 256 * 1024;

/// Edits of one document since the last message. Pushing is cheap: every edit shares the
/// text it produced.
#[derive(Debug, Default)]
pub struct PendingChanges {
    edits: Vec<TextDelta>,
    /// Length before the first edit, once there were too many edits to send one by one.
    whole: Option<usize>,
    moved: bool,
}

impl PendingChanges {
    /// Records one edit.
    pub fn push(&mut self, delta: TextDelta) {
        if self.whole.is_some() {
            return;
        }
        if self.edits.len() >= MAX_EDITS {
            self.whole = self.edits.first().map(old_length);
            self.edits.clear();
            return;
        }
        self.edits.push(delta);
    }

    /// Records that the visible lines moved.
    pub const fn moved(&mut self) {
        self.moved = true;
    }

    /// Whether nothing waits.
    pub const fn is_empty(&self) -> bool {
        self.edits.is_empty() && self.whole.is_none() && !self.moved
    }

    /// Takes everything for a message about `text` at `revision`.
    pub fn take(&mut self, revision: u64, text: Rope, visible: Option<Range<usize>>) -> Update {
        let edits = if let Some(old) = self.whole.take() {
            Edits::Whole(old)
        } else {
            Edits::List(std::mem::take(&mut self.edits))
        };
        self.moved = false;
        Update {
            revision,
            edits,
            text,
            visible,
        }
    }
}

#[derive(Debug)]
enum Edits {
    List(Vec<TextDelta>),
    /// Too many edits: the whole text of this old length was replaced.
    Whole(usize),
}

/// One `changed` message before it is encoded.
#[derive(Debug)]
pub struct Update {
    /// Revision after the edits.
    pub revision: u64,
    edits: Edits,
    /// Text at `revision`.
    pub text: Rope,
    /// Byte range of the visible lines, for visible-range tools.
    pub visible: Option<Range<usize>>,
}

impl Update {
    /// The message for a tool that receives `scope`.
    ///
    /// # Errors
    /// Fails when a full-text tool would receive more than [`MAX_FULL_TEXT`] bytes, or an edit
    /// does not fit the text it produced.
    pub fn params(&self, scope: TextScope) -> Result<ChangedParams, &'static str> {
        let length = self.text.len();
        let full = scope == TextScope::Full;
        let visible = (!full).then(|| excerpt(&self.text, self.visible.clone()));
        let whole = |old: usize| ChangedParams {
            changes: if full {
                Vec::new()
            } else {
                vec![Change {
                    range: 0..old,
                    new_len: length,
                    text: None,
                }]
            },
            length,
            text: full.then(|| self.text.to_string()),
            visible: visible.clone(),
        };
        let edits = match &self.edits {
            Edits::Whole(old) => return checked(whole(*old)),
            Edits::List(edits) => edits,
        };
        let inserted = edits.iter().fold(0usize, |total, edit| {
            total.saturating_add(edit.new_end.saturating_sub(edit.range.start))
        });
        if full && inserted > MAX_INSERTED {
            let old = edits.first().map_or(length, old_length);
            return checked(whole(old));
        }
        let changes = edits
            .iter()
            .map(|edit| {
                let start = edit.range.start;
                if start > edit.range.end || start > edit.new_end || edit.new_end > edit.after.len()
                {
                    return Err("invalid edit range");
                }
                let text = if full {
                    let slice = edit
                        .after
                        .try_slice(start..edit.new_end)
                        .map_err(|_| "invalid edit range")?;
                    Some(slice.to_string())
                } else {
                    None
                };
                Ok(Change {
                    range: edit.range.clone(),
                    new_len: edit.new_end - start,
                    text,
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(ChangedParams {
            changes,
            length,
            text: None,
            visible,
        })
    }
}

fn checked(params: ChangedParams) -> Result<ChangedParams, &'static str> {
    if params
        .text
        .as_ref()
        .is_some_and(|text| text.len() > MAX_FULL_TEXT)
    {
        return Err("the file is too large for this language tool");
    }
    Ok(params)
}

/// Length of the text before `edit`.
fn old_length(edit: &TextDelta) -> usize {
    edit.after
        .len()
        .saturating_sub(edit.new_end.saturating_sub(edit.range.start))
        .saturating_add(edit.range.end.saturating_sub(edit.range.start))
}

/// The visible lines of `text`, at most 256 KiB, on character boundaries.
pub fn excerpt(text: &Rope, visible: Option<Range<usize>>) -> Excerpt {
    let length = text.len();
    let range = visible.unwrap_or(0..length);
    let mut start = range.start.min(length);
    let mut end = range
        .end
        .clamp(start, length)
        .min(start.saturating_add(MAX_EXCERPT));
    while !text.is_char_boundary(start) {
        start -= 1;
    }
    while end > start && !text.is_char_boundary(end) {
        end -= 1;
    }
    Excerpt {
        range: start..end,
        text: text.slice(start..end).to_string(),
    }
}

#[cfg(test)]
mod tests;
