//! Pure Rust line-comment toggling (`Cmd+/`) across all supported languages.

use crate::{LanguageId, MoveLinesResult};

/// Comment delimiter style for a language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentSyntax {
    /// Prefix inserted before each line (e.g. `//`, `#`, `--`).
    Line(&'static str),
    /// Opening and closing delimiters wrapping each line (e.g. `/*`..`*/`, `<!--`..`-->`).
    Block {
        /// Opening delimiter (e.g. `"/*"` or `"<!--"`).
        open: &'static str,
        /// Closing delimiter (e.g. `"*/"` or `"-->"`).
        close: &'static str,
    },
}

/// Returns the preferred comment syntax for `language`, or `None` for plain text.
pub const fn comment_syntax_for_language(language: LanguageId) -> Option<CommentSyntax> {
    match language {
        LanguageId::Rust
        | LanguageId::TypeScript
        | LanguageId::Tsx
        | LanguageId::JavaScript
        | LanguageId::Jsx
        | LanguageId::Php
        | LanguageId::Go
        | LanguageId::Json
        | LanguageId::C
        | LanguageId::Cpp
        | LanguageId::CSharp
        | LanguageId::Java
        | LanguageId::Kotlin
        | LanguageId::Swift
        | LanguageId::Zig
        | LanguageId::Less
        | LanguageId::Scss => Some(CommentSyntax::Line("//")),
        LanguageId::Python
        | LanguageId::Shell
        | LanguageId::Fish
        | LanguageId::Toml
        | LanguageId::Yaml
        | LanguageId::Ruby
        | LanguageId::Dockerfile
        | LanguageId::Hcl
        | LanguageId::Make
        | LanguageId::Cmake => Some(CommentSyntax::Line("#")),
        LanguageId::Sql | LanguageId::Lua => Some(CommentSyntax::Line("--")),
        LanguageId::Css => Some(CommentSyntax::Block {
            open: "/*",
            close: "*/",
        }),
        LanguageId::Html | LanguageId::Xml | LanguageId::Xliff | LanguageId::Markdown => {
            Some(CommentSyntax::Block {
                open: "<!--",
                close: "-->",
            })
        }
        LanguageId::PlainText => None,
    }
}

#[derive(Debug, Clone, Copy)]
struct LineSpan<'a> {
    start: usize,
    content: &'a str,
}

/// Toggles comments on the active line or all lines intersected by `(selection_start, selection_end)`.
///
/// Returns `None` when `language` has no configured comment syntax (e.g. [`LanguageId::PlainText`]).
pub fn toggle_line_comment(
    text: &str,
    selection_start: usize,
    selection_end: usize,
    language: LanguageId,
) -> Option<MoveLinesResult> {
    let syntax = comment_syntax_for_language(language)?;
    let clamped_start = clamp_to_char_boundary(text, selection_start);
    let clamped_end = clamp_to_char_boundary(text, selection_end);
    let is_reversed = clamped_start > clamped_end;
    let (lo, hi) = if is_reversed {
        (clamped_end, clamped_start)
    } else {
        (clamped_start, clamped_end)
    };

    let lines = collect_lines(text);
    let first_line = line_of_offset(&lines, lo);
    let mut last_line = line_of_offset(&lines, hi);

    // Exclude a trailing line when the selection stops right at its column 0.
    if hi > lo
        && last_line > first_line
        && lines.get(last_line).is_some_and(|line| line.start == hi)
    {
        last_line -= 1;
    }

    let range_lines = lines.get(first_line..=last_line)?;
    let has_non_empty = range_lines.iter().any(|l| !l.content.trim().is_empty());

    let mut out = String::with_capacity(text.len().saturating_add(range_lines.len() * 6));
    let mut new_lo = lo;
    let mut new_hi = hi;

    let should_uncomment = should_uncomment_block(range_lines, syntax, has_non_empty);

    let min_indent = if should_uncomment || !has_non_empty {
        0
    } else {
        range_lines
            .iter()
            .filter(|l| !l.content.trim().is_empty())
            .map(|l| leading_whitespace_bytes(l.content))
            .min()
            .unwrap_or(0)
    };

    // Cumulative signed byte shift of the edits before each selection end.
    let mut lo_shift: isize = 0;
    let mut hi_shift: isize = 0;

    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        if idx < first_line || idx > last_line {
            out.push_str(line.content);
            continue;
        }

        let is_blank = line.content.trim().is_empty();
        if has_non_empty && is_blank {
            out.push_str(line.content);
            continue;
        }

        let (updated_line, splices) = match syntax {
            CommentSyntax::Line(prefix) => {
                if should_uncomment {
                    uncomment_line(line.content, prefix)
                } else {
                    comment_line(line.content, prefix, if is_blank { 0 } else { min_indent })
                }
            }
            CommentSyntax::Block { open, close } => {
                if should_uncomment {
                    uncomment_block_line(line.content, open, close)
                } else {
                    comment_block_line(
                        line.content,
                        open,
                        close,
                        if is_blank { 0 } else { min_indent },
                    )
                }
            }
        };

        // Edits on lines after an offset leave it alone; on earlier lines its column is past
        // every edit, so the whole change applies.
        for splice in &splices {
            if let Some(col) = lo.checked_sub(line.start) {
                lo_shift += splice.shift_for(col);
            }
            if let Some(col) = hi.checked_sub(line.start) {
                hi_shift += splice.shift_for(col);
            }
        }

        out.push_str(&updated_line);
    }

    new_lo = apply_signed_shift(new_lo, lo_shift).min(out.len());
    new_hi = apply_signed_shift(new_hi, hi_shift).min(out.len());
    new_lo = clamp_to_char_boundary(&out, new_lo);
    new_hi = clamp_to_char_boundary(&out, new_hi);

    let (selection_start, selection_end) = if is_reversed {
        (new_hi, new_lo)
    } else {
        (new_lo, new_hi)
    };

    Some(MoveLinesResult {
        text: out,
        selection_start,
        selection_end,
    })
}

fn should_uncomment_block(
    range_lines: &[LineSpan<'_>],
    syntax: CommentSyntax,
    has_non_empty: bool,
) -> bool {
    if !has_non_empty {
        return false;
    }
    match syntax {
        CommentSyntax::Line(prefix) => range_lines
            .iter()
            .filter(|l| !l.content.trim().is_empty())
            .all(|l| l.content.trim_start().starts_with(prefix)),
        CommentSyntax::Block { open, close } => range_lines
            .iter()
            .filter(|l| !l.content.trim().is_empty())
            .all(|l| {
                let trimmed = l.content.trim();
                trimmed.starts_with(open)
                    && trimmed.ends_with(close)
                    && trimmed.len() >= open.len() + close.len()
            }),
    }
}

/// One edit on a line: `removed` bytes at column `at` are replaced by `inserted` bytes.
#[derive(Debug, Clone, Copy, Default)]
struct Splice {
    at: usize,
    removed: usize,
    inserted: usize,
    /// Whether a caret exactly at `at` ends up after an insertion there (opening delimiters) or
    /// stays before it (closing delimiters).
    pushes_caret: bool,
}

impl Splice {
    const fn insert(at: usize, inserted: usize, pushes_caret: bool) -> Self {
        Self {
            at,
            removed: 0,
            inserted,
            pushes_caret,
        }
    }

    const fn remove(at: usize, removed: usize) -> Self {
        Self {
            at,
            removed,
            inserted: 0,
            pushes_caret: false,
        }
    }

    /// Signed shift this edit applies to an offset `col` bytes after the line start (past the
    /// line's end for offsets on later lines).
    ///
    /// An offset inside the removed text moves to the start of that text, so it never leaves
    /// its line.
    fn shift_for(self, col: usize) -> isize {
        let end = self.at.saturating_add(self.removed);
        let past = end < col || (end == col && (self.removed > 0 || self.pushes_caret));
        if past {
            signed(self.inserted) - signed(self.removed)
        } else if self.at < col {
            -signed(col - self.at)
        } else {
            0
        }
    }
}

fn signed(len: usize) -> isize {
    isize::try_from(len).unwrap_or(isize::MAX)
}

fn comment_line(line: &str, prefix: &str, indent: usize) -> (String, [Splice; 2]) {
    let col = clamp_to_char_boundary(line, indent.min(line.len()));
    let head = line.get(..col).unwrap_or("");
    let tail = line.get(col..).unwrap_or("");
    let insert = format!("{prefix} ");
    let splice = Splice::insert(col, insert.len(), true);
    (format!("{head}{insert}{tail}"), [splice, Splice::default()])
}

fn uncomment_line(line: &str, prefix: &str) -> (String, [Splice; 2]) {
    let indent = leading_whitespace_bytes(line);
    let head = line.get(..indent).unwrap_or("");
    let rest = line.get(indent..).unwrap_or("");
    let Some(after_prefix) = rest.strip_prefix(prefix) else {
        return (line.to_owned(), [Splice::default(); 2]);
    };
    let (trimmed, removed) = after_prefix
        .strip_prefix(' ')
        .map_or((after_prefix, prefix.len()), |after_space| {
            (after_space, prefix.len() + 1)
        });
    let splice = Splice::remove(indent, removed);
    (format!("{head}{trimmed}"), [splice, Splice::default()])
}

/// Wraps `line` from column `indent` as `open text close`. A caret before the text keeps its
/// character; a caret at the end of the text stays before the closing delimiter.
fn comment_block_line(line: &str, open: &str, close: &str, indent: usize) -> (String, [Splice; 2]) {
    let col = clamp_to_char_boundary(line, indent.min(line.len()));
    let head = line.get(..col).unwrap_or("");
    let tail = line.get(col..).unwrap_or("");
    let opening = Splice::insert(col, open.len() + 1, true);
    if tail.is_empty() {
        let closing = Splice::insert(col, close.len(), false);
        return (format!("{head}{open} {close}"), [opening, closing]);
    }
    let closing = Splice::insert(line.len(), close.len() + 1, false);
    (format!("{head}{open} {tail} {close}"), [opening, closing])
}

/// Removes `open` (plus one space) and `close` (plus one space before it) from a line wrapped
/// in a block comment, keeping its indentation and trailing whitespace.
fn uncomment_block_line(line: &str, open: &str, close: &str) -> (String, [Splice; 2]) {
    let unchanged = || (line.to_owned(), [Splice::default(); 2]);
    let indent = leading_whitespace_bytes(line);
    let head = line.get(..indent).unwrap_or("");
    let rest = line.get(indent..).unwrap_or("");
    let trimmed_end = rest.trim_end();
    let trailing_ws = rest.get(trimmed_end.len()..).unwrap_or("");
    let Some(without_open) = trimmed_end.strip_prefix(open) else {
        return unchanged();
    };
    let Some(inner) = without_open.strip_suffix(close) else {
        return unchanged();
    };
    let (inner, open_space) = inner.strip_prefix(' ').map_or((inner, 0), |s| (s, 1));
    let (inner, close_space) = inner.strip_suffix(' ').map_or((inner, 0), |s| (s, 1));
    let opening = Splice::remove(indent, open.len() + open_space);
    let inner_end = indent + open.len() + open_space + inner.len();
    let closing = Splice::remove(inner_end, close_space + close.len());
    (format!("{head}{inner}{trailing_ws}"), [opening, closing])
}

fn leading_whitespace_bytes(line: &str) -> usize {
    line.len().saturating_sub(line.trim_start().len())
}

const fn apply_signed_shift(offset: usize, shift: isize) -> usize {
    if shift >= 0 {
        offset.saturating_add(shift.unsigned_abs())
    } else {
        offset.saturating_sub(shift.unsigned_abs())
    }
}

fn collect_lines(text: &str) -> Vec<LineSpan<'_>> {
    let mut lines = Vec::new();
    let mut offset = 0usize;
    for part in text.split('\n') {
        lines.push(LineSpan {
            start: offset,
            content: part,
        });
        offset = offset.saturating_add(part.len()).saturating_add(1);
    }
    lines
}

fn line_of_offset(lines: &[LineSpan<'_>], offset: usize) -> usize {
    let idx = lines.partition_point(|line| line.start <= offset);
    idx.saturating_sub(1)
}

fn clamp_to_char_boundary(text: &str, offset: usize) -> usize {
    let mut idx = offset.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

#[cfg(test)]
mod tests;
