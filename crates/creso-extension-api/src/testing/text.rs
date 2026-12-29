//! Text the host owns (`text_buffer = true`), kept in a plain string.

use super::{TestDocument, TestError};
use crate::editors::{Effect, Replacement, TextUpdate, Transaction, method};

/// Even if every byte becomes a six-byte JSON escape, this leaves room for the envelope.
const CHUNK: usize = 512 * 1024;
/// Most edits in one transaction or batch.
const MAX_EDITS: usize = 1024;

impl TestDocument {
    /// Sends the whole text as version `revision`, in as many parts as CresoEdit would.
    ///
    /// # Errors
    /// Fails for an editor without a text buffer and as [`TestDocument::input`].
    pub fn set_text(&self, revision: u64, text: &str) -> Result<Effect, TestError> {
        let mut start = 0;
        loop {
            let end = text.floor_char_boundary(start + CHUNK);
            let part = text.get(start..end).unwrap_or_default();
            let last = end == text.len();
            let edits = vec![Replacement::new(start..start, part)];
            let effect = self.update_text(&TextUpdate::new(revision, start == 0, last, edits))?;
            if last {
                return Ok(effect);
            }
            start = end;
        }
    }

    /// Sends `edits` that lead to version `revision`, each relative to the text after the one
    /// before it. Send large changes with [`Self::set_text`], as CresoEdit does.
    ///
    /// # Errors
    /// As [`Self::set_text`].
    pub fn change_text(&self, revision: u64, edits: Vec<Replacement>) -> Result<Effect, TestError> {
        self.update_text(&TextUpdate::new(revision, false, true, edits))
    }

    fn update_text(&self, update: &TextUpdate) -> Result<Effect, TestError> {
        if !self.is_text_buffer() {
            return Err(TestError::protocol("the editor does not accept host text"));
        }
        let effect: Effect = self.request(method::TEXT, update)?;
        self.check(&effect)?;
        if effect.transaction.is_some() || (!update.last && effect != Effect::default()) {
            return Err(TestError::protocol("an unexpected reply to a text update"));
        }
        Ok(effect)
    }
}

/// Checks a proposed edit the way CresoEdit does before it applies any of it: `text` is the
/// buffer at version `revision`.
///
/// # Errors
/// Says why the transaction is refused: stale, empty, too many edits, overlapping or unordered
/// ranges, or a range that splits a character.
pub fn validate_transaction(
    transaction: &Transaction,
    revision: u64,
    text: &str,
) -> Result<(), TestError> {
    if transaction.revision != revision {
        return Err(TestError::protocol(
            "the transaction is for another version",
        ));
    }
    if transaction.edits.is_empty() || transaction.edits.len() > MAX_EDITS {
        return Err(TestError::protocol("no edits, or too many"));
    }
    // Where the next edit may start: after the one before, and never at the same byte.
    let mut free = 0;
    for Replacement { range, .. } in &transaction.edits {
        if range.start < free || text.get(range.clone()).is_none() {
            return Err(TestError::protocol(format!("invalid text range {range:?}")));
        }
        free = range.end.max(range.start + 1);
    }
    Ok(())
}

/// Applies a valid transaction to `text` and returns the same edits for
/// [`TestDocument::change_text`].
///
/// # Errors
/// As [`validate_transaction`]; `text` is unchanged then.
pub fn apply(
    transaction: &Transaction,
    revision: u64,
    text: &mut String,
) -> Result<Vec<Replacement>, TestError> {
    validate_transaction(transaction, revision, text)?;
    // From the end, so the ranges of the edits before stay valid.
    let edits: Vec<Replacement> = transaction.edits.iter().rev().cloned().collect();
    for edit in &edits {
        text.replace_range(edit.range.clone(), &edit.text);
    }
    Ok(edits)
}
