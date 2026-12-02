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
        | LanguageId::Zig => Some(CommentSyntax::Line("//")),
        LanguageId::Python
        | LanguageId::Shell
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

    // Track cumulative signed byte shift applied to lines strictly before `offset`.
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

        let (updated_line, edit_col, delta) = match syntax {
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

        let edit_pos = line.start.saturating_add(edit_col);
        if edit_pos <= lo {
            lo_shift += delta;
        }
        if edit_pos <= hi {
            hi_shift += delta;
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

fn comment_line(line: &str, prefix: &str, indent: usize) -> (String, usize, isize) {
    let col = clamp_to_char_boundary(line, indent.min(line.len()));
    let head = line.get(..col).unwrap_or("");
    let tail = line.get(col..).unwrap_or("");
    let insert = format!("{prefix} ");
    let delta = isize::try_from(insert.len()).unwrap_or(0);
    (format!("{head}{insert}{tail}"), col, delta)
}

fn uncomment_line(line: &str, prefix: &str) -> (String, usize, isize) {
    let indent = leading_whitespace_bytes(line);
    let head = line.get(..indent).unwrap_or("");
    let rest = line.get(indent..).unwrap_or("");
    let Some(after_prefix) = rest.strip_prefix(prefix) else {
        return (line.to_owned(), indent, 0);
    };
    let (trimmed, removed) = after_prefix
        .strip_prefix(' ')
        .map_or((after_prefix, prefix.len()), |after_space| {
            (after_space, prefix.len() + 1)
        });
    let delta = -isize::try_from(removed).unwrap_or(0);
    (format!("{head}{trimmed}"), indent, delta)
}

fn comment_block_line(
    line: &str,
    open: &str,
    close: &str,
    indent: usize,
) -> (String, usize, isize) {
    let col = clamp_to_char_boundary(line, indent.min(line.len()));
    let head = line.get(..col).unwrap_or("");
    let tail = line.get(col..).unwrap_or("");
    let updated = if tail.is_empty() {
        format!("{head}{open} {close}")
    } else {
        format!("{head}{open} {tail} {close}")
    };
    let delta = isize::try_from(updated.len())
        .unwrap_or(0)
        .saturating_sub(isize::try_from(line.len()).unwrap_or(0));
    (updated, col, delta)
}

fn uncomment_block_line(line: &str, open: &str, close: &str) -> (String, usize, isize) {
    let indent = leading_whitespace_bytes(line);
    let head = line.get(..indent).unwrap_or("");
    let rest = line.get(indent..).unwrap_or("");
    let trimmed_end = rest.trim_end();
    let trailing_ws = rest.get(trimmed_end.len()..).unwrap_or("");
    let Some(without_open) = trimmed_end.strip_prefix(open) else {
        return (line.to_owned(), indent, 0);
    };
    let Some(inner) = without_open.strip_suffix(close) else {
        return (line.to_owned(), indent, 0);
    };
    let inner = inner.strip_prefix(' ').unwrap_or(inner);
    let inner = inner.strip_suffix(' ').unwrap_or(inner);
    let updated = format!("{head}{inner}{trailing_ws}");
    let delta = isize::try_from(updated.len())
        .unwrap_or(0)
        .saturating_sub(isize::try_from(line.len()).unwrap_or(0));
    (updated, indent, delta)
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
mod tests {
    use std::error::Error;

    use super::*;

    #[test]
    fn toggles_php_single_line_and_roundtrips() -> Result<(), Box<dyn Error>> {
        let src = "<?php\n    $total = $a + $b;\n";
        let cursor = "<?php\n    $to".len();

        let commented = toggle_line_comment(src, cursor, cursor, LanguageId::Php)
            .ok_or("expected PHP comment")?;
        assert_eq!(commented.text, "<?php\n    // $total = $a + $b;\n");
        assert_eq!(commented.selection_start, cursor + 3);
        assert_eq!(commented.selection_end, cursor + 3);

        let uncommented = toggle_line_comment(
            &commented.text,
            commented.selection_start,
            commented.selection_end,
            LanguageId::Php,
        )
        .ok_or("expected PHP uncomment")?;
        assert_eq!(uncommented.text, src);
        assert_eq!(uncommented.selection_start, cursor);
        Ok(())
    }

    #[test]
    fn toggles_multiline_selection_at_common_indent_and_skips_blank_lines()
    -> Result<(), Box<dyn Error>> {
        let src = "fn demo() {\n    let a = 1;\n\n        let b = 2;\n}\n";
        let start = "fn demo() {\n".len();
        let end = "fn demo() {\n    let a = 1;\n\n        let b = 2;\n".len();

        // Trailing newline at column 0 of `}` must NOT comment `}`.
        let commented = toggle_line_comment(src, start, end, LanguageId::Rust)
            .ok_or("expected Rust comment")?;
        assert_eq!(
            commented.text,
            "fn demo() {\n    // let a = 1;\n\n    //     let b = 2;\n}\n"
        );

        let uncommented = toggle_line_comment(
            &commented.text,
            commented.selection_start,
            commented.selection_end,
            LanguageId::Rust,
        )
        .ok_or("expected Rust uncomment")?;
        assert_eq!(uncommented.text, src);
        Ok(())
    }

    #[test]
    fn mixed_commented_and_uncommented_lines_comment_all_first() -> Result<(), Box<dyn Error>> {
        let src = "# already\nprint('hi')\n";
        let commented = toggle_line_comment(src, 0, src.len(), LanguageId::Python)
            .ok_or("expected Python comment")?;
        assert_eq!(commented.text, "# # already\n# print('hi')\n");

        let uncommented =
            toggle_line_comment(&commented.text, 0, commented.text.len(), LanguageId::Python)
                .ok_or("expected Python uncomment")?;
        assert_eq!(uncommented.text, src);
        Ok(())
    }

    #[test]
    fn toggles_block_comments_for_html_and_css() -> Result<(), Box<dyn Error>> {
        let html = "  <div>Hello</div>\n";
        let c_html =
            toggle_line_comment(html, 4, 4, LanguageId::Html).ok_or("expected HTML comment")?;
        assert_eq!(c_html.text, "  <!-- <div>Hello</div> -->\n");
        let u_html = toggle_line_comment(&c_html.text, 4, 4, LanguageId::Html)
            .ok_or("expected HTML uncomment")?;
        assert_eq!(u_html.text, html);

        let css = "  color: red;\n";
        let c_css =
            toggle_line_comment(css, 2, 2, LanguageId::Css).ok_or("expected CSS comment")?;
        assert_eq!(c_css.text, "  /* color: red; */\n");
        let u_css = toggle_line_comment(&c_css.text, 2, 2, LanguageId::Css)
            .ok_or("expected CSS uncomment")?;
        assert_eq!(u_css.text, css);
        Ok(())
    }

    #[test]
    fn plain_text_returns_none_and_sql_uses_double_dash() -> Result<(), Box<dyn Error>> {
        assert!(toggle_line_comment("hello", 0, 0, LanguageId::PlainText).is_none());
        let sql = toggle_line_comment("SELECT 1;", 0, 0, LanguageId::Sql)
            .ok_or("expected SQL comment")?;
        assert_eq!(sql.text, "-- SELECT 1;");
        Ok(())
    }
}
