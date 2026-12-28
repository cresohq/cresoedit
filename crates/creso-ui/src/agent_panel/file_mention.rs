//! Detection of the `@word` that opens the composer's file menu.
//!
//! The input notifies its observers on every keystroke, caret move, and cursor blink, so the
//! detection reads the rope around the caret and allocates nothing until it finds an `@word`.

#[cfg(test)]
mod tests;

use std::ops::Range;
use std::path::Path;

use creso_agents::ContextAttachment;
use creso_kit::component::input::Rope;

/// Longest query the menu still follows; a longer word is treated as plain text.
const MAX_QUERY_BYTES: usize = 256;

/// An `@word` being typed at the caret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MentionQuery {
    /// UTF-8 byte range of `@word` in the draft.
    pub(super) range: Range<usize>,
    /// Text after the `@`.
    pub(super) text: String,
}

impl MentionQuery {
    /// Finds the byte range of an `@word` that ends at a collapsed caret, without copying text.
    ///
    /// The `@` must follow whitespace or the start of the draft (so e-mail addresses and an `@`
    /// inside a word open nothing), the caret must end the word, and the `@` must not be part of
    /// an inline attachment token (whose text also starts with `@`).
    pub(super) fn locate(
        text: &Rope,
        selection: Range<usize>,
        tokens: impl IntoIterator<Item = Range<usize>>,
    ) -> Option<Range<usize>> {
        let caret = selection.end;
        if !selection.is_empty() || caret > text.len() || !text.is_char_boundary(caret) {
            return None;
        }
        if text
            .chars_at(caret)
            .next()
            .is_some_and(|ch| !ch.is_whitespace())
        {
            return None;
        }
        let mut chars = text.chars_at(caret);
        let mut start = caret;
        let mut first = None;
        let mut at_signs = 0_usize;
        while let Some(ch) = chars.prev() {
            if ch.is_whitespace() {
                break;
            }
            start -= ch.len_utf8();
            if caret - start > MAX_QUERY_BYTES + 1 {
                return None;
            }
            at_signs += usize::from(ch == '@');
            first = Some(ch);
        }
        if first != Some('@') || at_signs != 1 {
            return None;
        }
        if tokens
            .into_iter()
            .any(|token| token.start <= start && start < token.end)
        {
            return None;
        }
        Some(start..caret)
    }

    /// The query for a `range` found by [`Self::locate`] in `text`.
    pub(super) fn new(text: &Rope, range: Range<usize>) -> Self {
        Self {
            text: text.slice(range.start + 1..range.end).to_string(),
            range,
        }
    }

    /// Whether `range` (from [`Self::locate`]) still holds exactly this query.
    pub(super) fn matches(&self, text: &Rope, range: &Range<usize>) -> bool {
        self.range == *range && text.slice(range.start + 1..range.end) == self.text.as_str()
    }
}

/// The chip for a picked file or folder: the same one dragging it onto the composer creates.
pub(super) fn mention_attachment(path: &Path) -> ContextAttachment {
    let label = path
        .file_name()
        .and_then(|name| name.to_str())
        .map_or_else(|| path.display().to_string(), ToOwned::to_owned);
    ContextAttachment {
        label,
        path: path.to_path_buf(),
        line_range: None,
        snippet: None,
        image: None,
        prompt_skill: false,
        inline_range: None,
    }
}
