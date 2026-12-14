//! Host-side checks for completion and formatting answers: limits, character boundaries, and
//! turning a formatting answer into the new text.

use creso_core::Rope;
use creso_extension_api::language::assist::MAX_COMPLETION_LINE;
use creso_extension_api::language::{CompletionItem, Completions, Formatted};

use super::MAX_FULL_TEXT;

/// Checks a completion answer for a request at `offset` in `text`.
///
/// # Errors
/// Names the first broken rule.
pub fn check_completions(
    answer: &Completions,
    offset: usize,
    text: &Rope,
) -> Result<(), &'static str> {
    answer.validate(offset, text.len())?;
    let splits = answer.items.iter().any(|item| {
        item.replace.as_ref().is_some_and(|range| {
            !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end)
        })
    });
    if splits {
        Err("completion range splits a character")
    } else {
        Ok(())
    }
}

/// The items of a completion answer (`null` means none), checked against `text`.
///
/// # Errors
/// Names the first broken rule.
pub fn completion_items(
    answer: Option<Completions>,
    offset: usize,
    text: &Rope,
) -> Result<Vec<CompletionItem>, &'static str> {
    let Some(answer) = answer else {
        return Ok(Vec::new());
    };
    check_completions(&answer, offset, text)?;
    Ok(answer.items)
}

/// The text after a formatting answer for `source`: `None` when nothing changes.
///
/// # Errors
/// Names the broken rule: invalid edits, ranges that split a character, or a text that is too
/// large.
pub fn formatted_text(
    source: &str,
    answer: Option<Formatted>,
) -> Result<Option<String>, &'static str> {
    let Some(answer) = answer else {
        return Ok(None);
    };
    answer.validate(source.len())?;
    let result = match (answer.text, answer.edits) {
        (Some(text), _) => text,
        (None, Some(edits)) => {
            let mut result = String::with_capacity(source.len());
            let mut copied = 0;
            for edit in &edits {
                let kept = source
                    .get(copied..edit.range.start)
                    .ok_or("formatting edit splits a character")?;
                if !source.is_char_boundary(edit.range.end) {
                    return Err("formatting edit splits a character");
                }
                result.push_str(kept);
                result.push_str(&edit.text);
                copied = edit.range.end;
            }
            result.push_str(source.get(copied..).unwrap_or_default());
            result
        }
        (None, None) => return Ok(None),
    };
    if result.len() > MAX_FULL_TEXT {
        return Err("formatted text too large");
    }
    let result = if result.contains("\r\n") {
        result.replace("\r\n", "\n")
    } else {
        result
    };
    Ok((result != source).then_some(result))
}

/// The cursor's line for a completion request: its start offset and its text, cut to
/// [`MAX_COMPLETION_LINE`] bytes around the cursor on character boundaries.
pub fn cursor_line(text: &Rope, offset: usize) -> (usize, String) {
    let offset = text.floor_char_boundary(offset.min(text.len()));
    let half = MAX_COMPLETION_LINE / 2;
    let mut start = offset;
    for ch in text.chars_at(offset).reversed() {
        if ch == '\n' || offset - start + ch.len_utf8() > half {
            break;
        }
        start -= ch.len_utf8();
    }
    let mut end = offset;
    for ch in text.chars_at(offset) {
        if ch == '\n' || ch == '\r' || end - start + ch.len_utf8() > MAX_COMPLETION_LINE {
            break;
        }
        end += ch.len_utf8();
    }
    (start, text.slice(start..end).to_string())
}

#[cfg(test)]
mod tests;
