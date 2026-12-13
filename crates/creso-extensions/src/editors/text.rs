//! Synchronization of an editor backed by the host's UTF-8 rope.
use std::ops::Range;
use std::sync::PoisonError;

use creso_core::Rope;

use super::{
    Effect, ExtensionError, FILE_DEADLINE, OpenDocument, Replacement, TextUpdate, Transaction,
    invalid, method, validate_effect,
};

// Even if every byte becomes a six-byte JSON escape, leave room for the envelope.
const CHUNK: usize = 512 * 1024;
const MAX_EDITS: usize = 1024;

/// A cheap snapshot after one edit. Only the inserted range crosses the wire.
#[derive(Debug)]
pub struct TextDelta {
    /// Byte range that was replaced.
    pub range: Range<usize>,
    /// End of the inserted text in the new rope.
    pub new_end: usize,
    /// Host text immediately after this edit.
    pub after: Rope,
}

/// A full reset or a batch of successive edit events.
#[derive(Debug)]
pub enum TextSync {
    /// Send the current text in bounded chunks.
    Snapshot(Rope),
    /// Incrementally update the extension mirror.
    Changes(Vec<TextDelta>),
}

impl TextSync {
    fn send(
        &self,
        revision: u64,
        mut emit: impl FnMut(TextUpdate) -> Result<(), ExtensionError>,
    ) -> Result<(), ExtensionError> {
        match self {
            Self::Snapshot(rope) => {
                let mut start = 0;
                loop {
                    let mut end = (start + CHUNK).min(rope.len());
                    while !rope.is_char_boundary(end) {
                        end -= 1;
                    }
                    emit(TextUpdate {
                        revision,
                        reset: start == 0,
                        last: end == rope.len(),
                        edits: vec![Replacement {
                            range: start..start,
                            text: rope.slice(start..end).to_string(),
                        }],
                    })?;
                    if end == rope.len() {
                        return Ok(());
                    }
                    start = end;
                }
            }
            Self::Changes(changes) => {
                let Some(last) = changes.last() else {
                    return Err(invalid("empty text change"));
                };
                let size = changes.iter().fold(0usize, |total, edit| {
                    total.saturating_add(edit.new_end.saturating_sub(edit.range.start))
                });
                if changes.len() > MAX_EDITS || size > CHUNK {
                    return Self::Snapshot(last.after.clone()).send(revision, emit);
                }
                let edits = changes
                    .iter()
                    .map(|edit| {
                        let start = edit.range.start;
                        if start > edit.new_end || edit.new_end > edit.after.len() {
                            return Err(invalid("invalid host edit range"));
                        }
                        let text = edit
                            .after
                            .try_slice(start..edit.new_end)
                            .map_err(|_| invalid("invalid host edit"))?;
                        Ok(Replacement {
                            range: edit.range.clone(),
                            text: text.to_string(),
                        })
                    })
                    .collect::<Result<_, ExtensionError>>()?;
                emit(TextUpdate {
                    revision,
                    reset: false,
                    last: true,
                    edits,
                })
            }
        }
    }
}

impl OpenDocument {
    /// Mirrors host text to the open document. Blocking. Discard the mirror on failure.
    ///
    /// # Errors
    /// Fails for a file-owned editor, session error or invalid reply.
    pub fn sync_text(&self, revision: u64, update: &TextSync) -> Result<Effect, ExtensionError> {
        if !self.text_buffer {
            return Err(invalid("editor does not accept host text"));
        }
        let _turn = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        let mut result = Effect::default();
        update.send(revision, |chunk| {
            let effect: Effect = self.request(method::TEXT, &chunk, FILE_DEADLINE)?;
            validate_effect(&effect)?;
            if effect.transaction.is_some() || (!chunk.last && effect != Effect::default()) {
                return Err(invalid("unexpected reply to text update"));
            }
            result = effect;
            Ok(())
        })?;
        Ok(result)
    }
}

/// Checks a whole undo step against the live buffer before applying any of it.
///
/// # Errors
/// Returns a user-facing reason if stale, ambiguous, oversized or outside UTF-8 boundaries.
pub fn validate_transaction(
    transaction: &Transaction,
    revision: u64,
    text: &Rope,
) -> Result<(), &'static str> {
    if transaction.revision != revision {
        return Err("The text changed before the extension replied. Try the edit again.");
    }
    if transaction.edits.is_empty() || transaction.edits.len() > MAX_EDITS {
        return Err("Invalid number of text edits.");
    }
    let mut previous: Option<&Range<usize>> = None;
    for edit in &transaction.edits {
        let range = &edit.range;
        if range.start > range.end
            || range.end > text.len()
            || !text.is_char_boundary(range.start)
            || !text.is_char_boundary(range.end)
            || previous.is_some_and(|prev| prev.end > range.start)
            || previous.is_some_and(|prev| prev.start == range.start)
        {
            return Err("The extension returned invalid text ranges.");
        }
        previous = Some(range);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_entire_stale_overlapping_or_split_utf8_edit() {
        let rope = Rope::from("a€b");
        let change = |range| Replacement {
            range,
            text: "z".into(),
        };
        let mut tx = Transaction {
            revision: 3,
            edits: vec![change(0..1), change(1..4), change(5..5)],
        };
        assert!(validate_transaction(&tx, 3, &rope).is_ok());
        assert!(validate_transaction(&tx, 4, &rope).is_err());
        for range in [
            0..1,
            2..4,
            1..3,
            5..6,
            4..usize::MAX,
            Range { start: 4, end: 1 },
        ] {
            tx.edits = vec![change(0..1), change(range)];
            assert!(validate_transaction(&tx, 3, &rope).is_err());
        }
    }

    #[test]
    fn snapshots_survive_empty_text_and_utf8_across_chunks() -> Result<(), ExtensionError> {
        for text in [String::new(), format!("{}💜end", "\0".repeat(CHUNK - 1))] {
            let mut mirror = String::new();
            let mut finished = false;
            TextSync::Snapshot(Rope::from(text.as_str())).send(4, |part| {
                assert!(!finished);
                assert_eq!(part.reset, mirror.is_empty());
                finished = part.last;
                for change in part.edits {
                    mirror.replace_range(change.range, &change.text);
                }
                Ok(())
            })?;
            assert!(finished);
            assert_eq!(mirror, text);
        }
        Ok(())
    }
}
