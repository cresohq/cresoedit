//! Text transforms EditorConfig applies when a file is saved.

use std::borrow::Cow;

use super::resolve::EditorConfigProperties;

/// The save-time edits configured for a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveTransforms {
    /// Remove whitespace before every line break and at the end of the text.
    pub trim_trailing_whitespace: bool,
    /// `Some(true)`: end with exactly one line break unless empty (extra blank lines are kept);
    /// `Some(false)`: remove all trailing line breaks.
    pub insert_final_newline: Option<bool>,
}

impl EditorConfigProperties {
    /// The save transforms these properties ask for, or `None` when there is nothing to do.
    #[must_use]
    pub fn save_transforms(&self) -> Option<SaveTransforms> {
        let transforms = SaveTransforms {
            trim_trailing_whitespace: self.trim_trailing_whitespace == Some(true),
            insert_final_newline: self.insert_final_newline,
        };
        (transforms.trim_trailing_whitespace || transforms.insert_final_newline.is_some())
            .then_some(transforms)
    }
}

impl SaveTransforms {
    /// Applies the transforms; borrows `text` when nothing changes. Keeps `\r\n` line breaks.
    #[must_use]
    pub fn apply<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let mut out = if self.trim_trailing_whitespace {
            trim_trailing_whitespace(text)
        } else {
            Cow::Borrowed(text)
        };
        match self.insert_final_newline {
            Some(true) if !out.is_empty() && !out.ends_with('\n') => {
                let line_break = if out.contains("\r\n") { "\r\n" } else { "\n" };
                out.to_mut().push_str(line_break);
            }
            Some(false) => {
                let kept = out.trim_end_matches(['\n', '\r']).len();
                if kept != out.len() {
                    out.to_mut().truncate(kept);
                }
            }
            _ => {}
        }
        out
    }
}

/// Trims a line (without its `\n`), keeping one `\r` if it ended with one (a CRLF break).
/// Stray carriage returns before the trailing spaces are trimmed with them.
fn trim_line(line: &str) -> (&str, &str) {
    let cr = if line.ends_with('\r') { "\r" } else { "" };
    (
        line.trim_end_matches(|ch: char| ch != '\n' && ch.is_whitespace()),
        cr,
    )
}

fn trim_trailing_whitespace(text: &str) -> Cow<'_, str> {
    let needs_trim = text.split('\n').any(|line| {
        let (body, cr) = trim_line(line);
        body.len() + cr.len() != line.len()
    });
    if !needs_trim {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let (body, cr) = trim_line(line);
        out.push_str(body);
        out.push_str(cr);
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests;
