//! Completion and formatting from language tools (capabilities [`COMPLETION_CAPABILITY`] and
//! [`FORMATTING_CAPABILITY`]).
//!
//! A `[[language_tools]]` entry declares `completion = true` (with optional
//! `trigger_characters`) or `formatting = true`. The host only asks tools that declare the
//! feature and whose session negotiated its capability.
//!
//! - [`super::method::COMPLETE`] with [`CompleteParams`]: the completion popup opened or a
//!   trigger character was typed. Answer with `null` or [`Completions`] quickly: the host waits
//!   at most [`COMPLETION_BUDGET_MS`] and cancels the request when the user keeps typing.
//! - [`super::method::FORMAT`] with [`FormatParams`]: Format Document or Format on save. Answer
//!   with `null` (nothing to change) or [`Formatted`].
//!
//! Both requests carry the document's revision. They carry the document's handle when the
//! document is open with the same tool; otherwise the parameters hold everything needed.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::editors::Replacement;

/// Optional capability: the tool answers [`super::method::COMPLETE`].
pub const COMPLETION_CAPABILITY: &str = "language.completion";
/// Optional capability: the tool answers [`super::method::FORMAT`].
pub const FORMATTING_CAPABILITY: &str = "language.formatting";
/// How long the host waits for completions, in milliseconds.
pub const COMPLETION_BUDGET_MS: u64 = 300;
/// Most completion items in one answer.
pub const MAX_COMPLETIONS: usize = 200;
/// Longest completion label or detail in bytes.
pub const MAX_COMPLETION_LABEL: usize = 256;
/// Longest text a completion inserts, in bytes.
pub const MAX_COMPLETION_INSERT: usize = 4096;
/// Most edits in one formatting answer.
pub const MAX_FORMAT_EDITS: usize = 16_384;
/// Most trigger characters per tool.
pub const MAX_TRIGGER_CHARACTERS: usize = 8;
/// Longest line sent with a completion request, in bytes; longer lines are cut around the
/// cursor.
pub const MAX_COMPLETION_LINE: usize = 4096;

/// Parameters of [`super::method::COMPLETE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct CompleteParams {
    /// Id of the `[[language_tools]]` entry.
    pub tool: String,
    /// Absolute path, or `ssh://host/path` for a file of a remote project.
    pub path: String,
    /// Language key of the file.
    pub language: String,
    /// Byte offset of the cursor in the document.
    pub offset: usize,
    /// Length of the document in bytes.
    pub length: usize,
    /// Byte offset in the document where `line` starts.
    pub line_start: usize,
    /// The text of the cursor's line without its line break, at most [`MAX_COMPLETION_LINE`]
    /// bytes around the cursor.
    pub line: String,
    /// The trigger character just typed, when one opened the request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<String>,
}

/// One completion item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct CompletionItem {
    /// What the popup shows, one line of at most [`MAX_COMPLETION_LABEL`] bytes.
    pub label: String,
    /// A short note shown next to the label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Plain text to insert, at most [`MAX_COMPLETION_INSERT`] bytes; the label when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insert: Option<String>,
    /// Where the cursor goes, as a byte offset into the inserted text; its end when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<usize>,
    /// Range of the document the item replaces; it must contain the request's offset. The
    /// word before the cursor when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replace: Option<Range<usize>>,
}

impl CompletionItem {
    /// A plain item that inserts its label.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            detail: None,
            insert: None,
            cursor: None,
            replace: None,
        }
    }

    /// The text the item inserts.
    pub fn text(&self) -> &str {
        self.insert.as_deref().unwrap_or(&self.label)
    }

    /// Checks the limits for a request at `offset` in a document of `length` bytes. Character
    /// boundaries of `replace` are checked by the host, which has the text.
    ///
    /// # Errors
    /// Names the broken rule.
    pub fn validate(&self, offset: usize, length: usize) -> Result<(), &'static str> {
        if !super::valid_line(&self.label, MAX_COMPLETION_LABEL) {
            return Err("invalid completion label");
        }
        if self
            .detail
            .as_deref()
            .is_some_and(|detail| !super::valid_line(detail, MAX_COMPLETION_LABEL))
        {
            return Err("invalid completion detail");
        }
        let text = self.text();
        if text.len() > MAX_COMPLETION_INSERT {
            return Err("completion text too long");
        }
        if self
            .cursor
            .is_some_and(|cursor| cursor > text.len() || !text.is_char_boundary(cursor))
        {
            return Err("completion cursor outside its text");
        }
        if self
            .replace
            .as_ref()
            .is_some_and(|range| range.start > offset || offset > range.end || range.end > length)
        {
            return Err("completion range must contain the cursor");
        }
        Ok(())
    }
}

/// Answer to [`super::method::COMPLETE`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Completions {
    /// Items in the order they should appear, at most [`MAX_COMPLETIONS`].
    pub items: Vec<CompletionItem>,
}

impl Completions {
    /// Checks every limit for a request at `offset` in a document of `length` bytes.
    ///
    /// # Errors
    /// Names the first broken rule.
    pub fn validate(&self, offset: usize, length: usize) -> Result<(), &'static str> {
        if self.items.len() > MAX_COMPLETIONS {
            return Err("too many completions");
        }
        self.items
            .iter()
            .try_for_each(|item| item.validate(offset, length))
    }
}

/// Parameters of [`super::method::FORMAT`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct FormatParams {
    /// Id of the `[[language_tools]]` entry.
    pub tool: String,
    /// Absolute path, or `ssh://host/path` for a file of a remote project.
    pub path: String,
    /// Language key of the file.
    pub language: String,
    /// The whole text to format.
    pub text: String,
    /// Columns per indentation level in the editor.
    pub tab_size: usize,
    /// Whether the editor indents with tabs instead of spaces.
    pub hard_tabs: bool,
}

/// Answer to [`super::method::FORMAT`]: either the whole formatted text or edits.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Formatted {
    /// The whole formatted text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Disjoint edits with increasing starts, relative to the request's text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edits: Option<Vec<Replacement>>,
}

impl Formatted {
    /// An answer with the whole formatted text.
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: Some(text.into()),
            edits: None,
        }
    }

    /// An answer with edits.
    pub const fn edits(edits: Vec<Replacement>) -> Self {
        Self {
            text: None,
            edits: Some(edits),
        }
    }

    /// Checks the answer for a request text of `length` bytes. Character boundaries are checked
    /// by the host.
    ///
    /// # Errors
    /// Names the broken rule.
    pub fn validate(&self, length: usize) -> Result<(), &'static str> {
        match (&self.text, &self.edits) {
            (Some(_), None) => Ok(()),
            (None, Some(edits)) if edits.len() <= MAX_FORMAT_EDITS => {
                if super::valid_edits(edits, length) {
                    Ok(())
                } else {
                    Err("invalid formatting edit range")
                }
            }
            (None, Some(_)) => Err("too many formatting edits"),
            _ => Err("answer with either text or edits"),
        }
    }
}

/// Whether `trigger` can be a trigger character: one printable character that is neither
/// whitespace nor part of a word (those open completions anyway).
pub fn valid_trigger(trigger: &str) -> bool {
    let mut chars = trigger.chars();
    matches!(
        (chars.next(), chars.next()),
        (Some(c), None) if !c.is_whitespace() && !c.is_control() && !c.is_alphanumeric() && c != '_'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_items_need_a_label_and_a_range_around_the_cursor() {
        let mut item = CompletionItem::new("println!");
        assert_eq!(item.validate(4, 10), Ok(()));
        assert_eq!(item.text(), "println!");
        item.replace = Some(2..4);
        assert_eq!(item.validate(4, 10), Ok(()));
        item.replace = Some(5..6);
        assert!(item.validate(4, 10).is_err());
        item.replace = Some(2..11);
        assert!(item.validate(4, 10).is_err());
        item.replace = None;
        item.insert = Some("é()".into());
        item.cursor = Some(1);
        assert!(item.validate(4, 10).is_err());
        item.cursor = Some(3);
        assert_eq!(item.validate(4, 10), Ok(()));
        assert!(CompletionItem::new(" ").validate(0, 0).is_err());
        assert!(CompletionItem::new("a\nb").validate(0, 0).is_err());
    }

    #[test]
    fn formatting_answers_carry_text_or_ordered_edits() {
        assert_eq!(Formatted::text("x").validate(3), Ok(()));
        assert!(Formatted::default().validate(3).is_err());
        let edit = |range: Range<usize>| Replacement {
            range,
            text: String::new(),
        };
        assert_eq!(
            Formatted::edits(vec![edit(0..1), edit(2..3)]).validate(3),
            Ok(())
        );
        assert!(
            Formatted::edits(vec![edit(2..3), edit(0..1)])
                .validate(3)
                .is_err()
        );
        assert!(Formatted::edits(vec![edit(2..4)]).validate(3).is_err());
        assert_eq!(Formatted::edits(Vec::new()).validate(3), Ok(()));
    }

    #[test]
    fn trigger_characters_are_single_punctuation() {
        assert!(valid_trigger("."));
        assert!(valid_trigger(":"));
        assert!(!valid_trigger("::"));
        assert!(!valid_trigger("a"));
        assert!(!valid_trigger("_"));
        assert!(!valid_trigger(" "));
        assert!(!valid_trigger(""));
    }
}
