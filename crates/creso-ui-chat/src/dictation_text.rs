//! Adds a finished dictation to the message field.
//!
//! The field stays editable while a dictation records and transcribes, so the transcript is
//! inserted into whatever it holds by then. Nothing may write back an older copy of the text.

use std::ops::Range;

use creso_kit::component::input::{InputContent, TextareaState};
use creso_kit::{Context, Window};

/// Inserts `transcript` after the text in `input` as one undo step. Inline tokens stay.
pub(super) fn insert_transcript(
    input: &mut TextareaState,
    transcript: &str,
    window: &mut Window,
    cx: &mut Context<'_, TextareaState>,
) {
    let existing = input.value();
    let Some(addition) = transcript_addition(&existing, transcript) else {
        return;
    };
    let end = existing.len();
    let caret = caret_to_keep(&input.selected_range(), end);
    input.set_selected_range(end..end, cx);
    input.insert(addition, window, cx);
    if let Some(caret) = caret {
        input.set_selected_range(caret..caret, cx);
    }
}

/// A draft that is not in the composer, with `transcript` at its end.
pub(super) fn with_transcript(content: &InputContent, transcript: &str) -> InputContent {
    let Some(addition) = transcript_addition(content.text(), transcript) else {
        return content.clone();
    };
    let text = InputContent::new(format!("{}{addition}", content.text()));
    let tokens = content.tokens().iter();
    tokens.fold(text, |text, span| {
        // The text before the addition is the same, so every token fits. Without it, its text
        // would still be there.
        let with_token = text
            .clone()
            .with_token(span.range().clone(), span.token().clone());
        with_token.unwrap_or(text)
    })
}

/// What to append to `existing` for `transcript`, or `None` when nothing was said.
fn transcript_addition(existing: &str, transcript: &str) -> Option<String> {
    let transcript = transcript.trim();
    if transcript.is_empty() {
        None
    } else if existing.is_empty() || existing.ends_with(char::is_whitespace) {
        Some(transcript.to_owned())
    } else {
        Some(format!(" {transcript}"))
    }
}

/// The caret position to go back to when the user is writing inside the text. Otherwise the caret
/// follows the transcript; a selection is dropped, so that the next key does not replace it.
fn caret_to_keep(selection: &Range<usize>, end: usize) -> Option<usize> {
    (selection.is_empty() && selection.start < end).then_some(selection.start)
}

#[cfg(test)]
mod tests;
