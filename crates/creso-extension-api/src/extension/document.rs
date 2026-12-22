//! Commands that work on the whole focused document: its text on the way in, edits and files to
//! open on the way out.
//!
//! A command declares `access = "read-document"` or `access = "edit-document"` and then receives
//! a [`Document`]. With `edit-document` it may answer with [`super::Effect::EditDocument`]. Every
//! command may answer with [`super::Effect::OpenFile`].

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::editors::Replacement;

/// Largest document a command receives, in bytes. The host refuses to run it on larger ones.
pub const MAX_DOCUMENT: usize = 2 * 1024 * 1024;
/// Most edits of one [`super::Effect::EditDocument`].
pub const MAX_EDITS: usize = 10_000;
/// Most text all edits of one [`super::Effect::EditDocument`] insert, in bytes.
pub const MAX_EDIT_TEXT: usize = 4 * 1024 * 1024;
/// Longest path of [`super::Effect::OpenFile`] in bytes.
pub const MAX_OPEN_PATH: usize = 4_096;

/// The focused document at the moment the command ran, including unsaved changes.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Document {
    /// Path of the file: a local path, or `ssh://host/path` in SSH projects. Absent for a file
    /// that was never saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Editor language key.
    pub language: String,
    /// The whole text, at most [`MAX_DOCUMENT`] bytes.
    pub text: String,
    /// Selected byte range of `text`. An empty range is the cursor.
    pub selection: Range<usize>,
}

impl Document {
    /// An unsaved document with `text` and `selection`; add the path with
    /// [`Document::with_path`].
    pub fn new(
        language: impl Into<String>,
        text: impl Into<String>,
        selection: Range<usize>,
    ) -> Self {
        Self {
            path: None,
            language: language.into(),
            text: text.into(),
            selection,
        }
    }

    /// The selected text, empty when there is only a cursor.
    pub fn selected(&self) -> &str {
        self.text.get(self.selection.clone()).unwrap_or_default()
    }

    /// The whole line around the start of the selection, without its line break.
    pub fn line(&self) -> &str {
        let start = self.selection.start.min(self.text.len());
        let before = self.text.get(..start).unwrap_or_default();
        let from = before.rfind('\n').map_or(0, |index| index + 1);
        let line = self.text.get(from..).unwrap_or_default();
        line.split('\n')
            .next()
            .unwrap_or_default()
            .trim_end_matches('\r')
    }
}

with!(Document {
    with_path(path: some String),
});

/// Checks the edits of [`super::Effect::EditDocument`] against the `text` they were made for:
/// sorted, disjoint, on character boundaries and within the limits. `selection` refers to the
/// text after the edits.
///
/// # Errors
/// Names the broken rule.
pub fn validate_edits(
    edits: &[Replacement],
    selection: Option<&Range<usize>>,
    text: &str,
) -> Result<(), &'static str> {
    if edits.len() > MAX_EDITS {
        return Err("the command made too many edits");
    }
    if !crate::language::valid_edits(edits, text.len()) {
        return Err("the command's edits overlap, are out of order or outside the document");
    }
    if !edits.iter().all(|edit| {
        text.is_char_boundary(edit.range.start) && text.is_char_boundary(edit.range.end)
    }) {
        return Err("the command's edits split a character");
    }
    let inserted: usize = edits.iter().map(|edit| edit.text.len()).sum();
    if inserted > MAX_EDIT_TEXT {
        return Err("the command inserts too much text");
    }
    let removed: usize = edits.iter().map(|edit| edit.range.len()).sum();
    let length = text.len() - removed + inserted;
    if selection.is_some_and(|range| range.start > range.end || range.end > length) {
        return Err("the command's selection is outside the document");
    }
    Ok(())
}

/// Checks the target of [`super::Effect::OpenFile`]. The host also restricts it to the project.
///
/// # Errors
/// Names the broken rule.
pub fn validate_open(
    path: &str,
    line: Option<u32>,
    column: Option<u32>,
) -> Result<(), &'static str> {
    if path.is_empty() || path.len() > MAX_OPEN_PATH || path.chars().any(char::is_control) {
        return Err("the command opens an invalid path");
    }
    if line == Some(0) || column == Some(0) {
        return Err("lines and columns start at 1");
    }
    if column.is_some() && line.is_none() {
        return Err("a column needs a line");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(range: Range<usize>, text: &str) -> Replacement {
        Replacement {
            range,
            text: text.into(),
        }
    }

    #[test]
    fn selections_and_lines_are_read_from_the_text() {
        let mut document = Document {
            path: None,
            language: "plain".into(),
            text: "one\r\ntwo three\nfour".into(),
            selection: 9..14,
        };
        assert_eq!(
            (document.selected(), document.line()),
            ("three", "two three")
        );
        document.selection = 1..1;
        assert_eq!((document.selected(), document.line()), ("", "one"));
        document.selection = 99..120;
        assert_eq!((document.selected(), document.line()), ("", "four"));
    }

    #[test]
    fn edits_are_ordered_and_stay_on_characters() {
        let text = "aé b";
        let ok = [edit(0..1, "x"), edit(3..4, "")];
        assert_eq!(validate_edits(&ok, Some(&(0..4)), text), Ok(()));
        assert!(validate_edits(&ok, Some(&(0..5)), text).is_err());
        assert!(validate_edits(&[edit(2..3, "")], None, text).is_err());
        assert!(validate_edits(&[edit(3..4, ""), edit(0..1, "")], None, text).is_err());
        assert!(validate_edits(&[edit(4..9, "")], None, text).is_err());
        let many: Vec<_> = (0..=MAX_EDITS).map(|_| edit(0..0, "")).collect();
        assert!(validate_edits(&many, None, text).is_err());
        let large = "x".repeat(MAX_EDIT_TEXT + 1);
        assert!(validate_edits(&[edit(0..0, &large)], None, text).is_err());
    }

    #[test]
    fn open_targets_have_a_path_and_one_based_positions() {
        assert_eq!(validate_open("src/main.rs", Some(3), Some(1)), Ok(()));
        assert_eq!(validate_open("src/main.rs", None, None), Ok(()));
        for (path, line, column) in [
            ("", None, None),
            ("a\nb", None, None),
            ("a", Some(0), None),
            ("a", None, Some(2)),
        ] {
            assert!(validate_open(path, line, column).is_err(), "{path:?}");
        }
    }
}
