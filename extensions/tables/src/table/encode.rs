//! Writing values back as fields, and the tab-separated clipboard format.

use std::borrow::Cow;

use super::{Delimiter, Table};

/// Whether `value` must be quoted to stay one field.
pub(crate) fn needs_quotes(value: &str, delimiter: Delimiter) -> bool {
    value
        .bytes()
        .any(|byte| matches!(byte, b'"' | b'\n' | b'\r') || byte == delimiter.byte())
}

/// `value` as raw field text.
///
/// It is quoted (with `"` doubled) when it must be or when `keep_quotes` asks to keep the
/// cell's existing style; otherwise it is written as it is, so leading zeros and
/// formula-like text stay literal.
pub(crate) fn encode_field(value: &str, delimiter: Delimiter, keep_quotes: bool) -> Cow<'_, str> {
    if !keep_quotes && !needs_quotes(value, delimiter) {
        return Cow::Borrowed(value);
    }
    let mut field = String::with_capacity(value.len() + 2);
    field.push('"');
    for ch in value.chars() {
        if ch == '"' {
            field.push('"');
        }
        field.push(ch);
    }
    field.push('"');
    Cow::Owned(field)
}

/// A block of values as tab-separated text, one line per row (the clipboard format that
/// spreadsheets read).
pub(crate) fn block_to_tsv(rows: &[Vec<String>]) -> String {
    let mut text = String::new();
    for (index, row) in rows.iter().enumerate() {
        if index > 0 {
            text.push('\n');
        }
        for (column, value) in row.iter().enumerate() {
            if column > 0 {
                text.push('\t');
            }
            text.push_str(&encode_field(value, Delimiter::Tab, false));
        }
    }
    text
}

/// Clipboard text as a block of values, read as tab-separated text.
///
/// Without tabs that is one value per line. Quoted values are unquoted, so a block copied
/// with [`block_to_tsv`] pastes back unchanged, also from a single column. A final line break
/// does not add an empty row.
pub(crate) fn parse_clipboard(text: &str) -> Vec<Vec<String>> {
    let rope = creso_core::Rope::from_str(text);
    if let Ok(table) = Table::parse(&rope, Delimiter::Tab) {
        return (0..table.row_count())
            .map(|row| {
                let cells = table.record(row).map_or(0, |record| record.cells().len());
                (0..cells.max(1))
                    .map(|column| table.value(&rope, row, column))
                    .collect()
            })
            .collect();
    }
    let text = text.strip_suffix('\n').unwrap_or(text);
    let text = text.strip_suffix('\r').unwrap_or(text);
    text.split('\n')
        .map(|line| vec![line.strip_suffix('\r').unwrap_or(line).to_owned()])
        .collect()
}
