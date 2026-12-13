//! Grid operations as text edits. Cells that an operation does not change keep their raw
//! bytes; edits come back sorted by position and never overlap.

use std::collections::BTreeMap;
use std::ops::Range;

use super::encode::encode_field;
use super::parse::parse_chunks;
use super::{Delimiter, Table, rope_text};
use creso_core::Rope;

/// Above this many edits, an operation is applied as one edit over the touched range (one
/// replacement is far cheaper for the editor than thousands).
const MAX_SEPARATE_EDITS: usize = 32;

/// Replace `range` (byte offsets in the text before the edit) with `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TextEdit {
    pub(crate) range: Range<usize>,
    pub(crate) text: String,
}

/// New cell values by row, then column.
pub(crate) type CellChanges = BTreeMap<usize, BTreeMap<usize, String>>;

/// Sets cell values. Short rows get empty cells up to a changed column, and rows past the end
/// are appended. Clearing a cell a row does not have changes nothing.
pub(crate) fn set_cells(table: &Table, rope: &Rope, changes: &CellChanges) -> Vec<TextEdit> {
    let delimiter = table.delimiter();
    let mut edits = Vec::new();
    let mut appended: BTreeMap<usize, String> = BTreeMap::new();
    for (&row, values) in changes {
        let Some(record) = table.record(row) else {
            if values.values().all(String::is_empty) {
                continue;
            }
            let cells = values
                .iter()
                .filter(|(_, value)| !value.is_empty())
                .map(|(&column, value)| (column, value.as_str()));
            appended.insert(row, join_new(cells, delimiter));
            continue;
        };
        let existing = record.cells().len();
        let width = values
            .iter()
            .filter(|&(&column, value)| column < existing || !value.is_empty())
            .map(|(&column, _)| column + 1)
            .max()
            .unwrap_or(0)
            .max(existing);
        let mut text = String::new();
        for column in 0..width {
            if column > 0 {
                text.push(delimiter.as_char());
            }
            let quoted = record.cells().get(column).is_some_and(|span| span.quoted());
            if let Some(value) = values.get(&column) {
                text.push_str(&encode_field(value, delimiter, quoted));
            } else {
                text.push_str(&table.raw_cell(rope, row, column).unwrap_or_default());
                // The unclosed quote of the text's last cell would swallow new cells after
                // it; closing it keeps its value.
                let open = table.ends_in_open_quote()
                    && row + 1 == table.row_count()
                    && column + 1 == existing;
                if open && column + 1 < width {
                    text.push('"');
                }
            }
        }
        let range = record.start()..record.content_end();
        if rope_text(rope, range.clone()) != text {
            edits.push(TextEdit { range, text });
        }
    }
    if let Some(&last) = appended.keys().next_back() {
        let lines: Vec<String> = (table.row_count()..=last)
            .map(|row| appended.remove(&row).unwrap_or_default())
            .collect();
        edits.push(append_lines(table, rope, &lines));
    }
    coalesce(rope, edits)
}

/// The record text of new cells given as (column, value), padded with empty cells.
fn join_new<'a>(cells: impl Iterator<Item = (usize, &'a str)>, delimiter: Delimiter) -> String {
    let mut text = String::new();
    let mut next = 0;
    for (column, value) in cells {
        while next < column {
            text.push(delimiter.as_char());
            next += 1;
        }
        text.push_str(&encode_field(value, delimiter, false));
    }
    text
}

/// Appends records after the last one, keeping whether the text ends with a line break.
fn append_lines(table: &Table, rope: &Rope, lines: &[String]) -> TextEdit {
    let last = table.records().last();
    let mut text = String::new();
    if table.ends_in_open_quote() {
        // Closing the quote keeps the last value as it reads now.
        text.push('"');
    }
    if let Some(record) = last.filter(|record| !record.has_terminator()) {
        let ends_with_cr = rope.get_byte(record.content_end().wrapping_sub(1)) == Some(b'\r');
        // A carriage return right before the new line break would become part of it.
        text.push_str(if ends_with_cr && !table.ends_in_open_quote() {
            "\r\n"
        } else {
            "\n"
        });
    }
    text.push_str(&lines.join("\n"));
    if last.is_some_and(super::Record::has_terminator) {
        text.push('\n');
    }
    TextEdit {
        range: rope.len()..rope.len(),
        text,
    }
}

/// An empty record with as many cells as the widest row.
fn empty_record(table: &Table) -> String {
    let separators = table.column_count().saturating_sub(1);
    std::iter::repeat_n(table.delimiter().as_char(), separators).collect()
}

/// Inserts `count` empty rows before row `at` (appends them when `at` is past the end).
pub(crate) fn insert_rows(table: &Table, rope: &Rope, at: usize, count: usize) -> Vec<TextEdit> {
    if count == 0 {
        return Vec::new();
    }
    let empty = empty_record(table);
    let Some(record) = table.record(at) else {
        return vec![append_lines(table, rope, &vec![empty; count])];
    };
    let mut text = String::with_capacity((empty.len() + 1) * count);
    for _ in 0..count {
        text.push_str(&empty);
        text.push('\n');
    }
    vec![TextEdit {
        range: record.start()..record.start(),
        text,
    }]
}

/// Deletes rows (indices sorted or not; duplicates and missing rows are ignored). Deleting
/// the last row keeps whether the text ends with a line break.
pub(crate) fn delete_rows(table: &Table, rope: &Rope, rows: &[usize]) -> Vec<TextEdit> {
    let mut rows: Vec<usize> = rows
        .iter()
        .copied()
        .filter(|&row| row < table.row_count())
        .collect();
    rows.sort_unstable();
    rows.dedup();
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for &row in &rows {
        let Some(record) = table.record(row) else {
            continue;
        };
        let mut range = record.start()..record.end();
        if !record.has_terminator() {
            // The new last row gives up its line break instead.
            let survivor = (0..row)
                .rev()
                .find(|other| rows.binary_search(other).is_err());
            if let Some(previous) = survivor.and_then(|row| table.record(row)) {
                range.start = previous.content_end();
            }
        }
        ranges.push(range);
    }
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if last.end >= range.start => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    let edits = merged
        .into_iter()
        .map(|range| TextEdit {
            range,
            text: String::new(),
        })
        .collect();
    coalesce(rope, edits)
}

/// Inserts an empty column before column `at` in every row that reaches it.
pub(crate) fn insert_column(table: &Table, rope: &Rope, at: usize) -> Vec<TextEdit> {
    let separator = table.delimiter().as_char().to_string();
    let edits = table
        .records()
        .iter()
        .filter_map(|record| {
            let position = match record.cells().len() {
                len if len > at => record.cell_range(at)?.start,
                len if len == at => record.content_end(),
                _ => return None,
            };
            Some(TextEdit {
                range: position..position,
                text: separator.clone(),
            })
        })
        .collect();
    coalesce(rope, edits)
}

/// Deletes the columns in `columns` from every row that has them.
pub(crate) fn delete_columns(table: &Table, rope: &Rope, columns: Range<usize>) -> Vec<TextEdit> {
    if columns.is_empty() {
        return Vec::new();
    }
    let edits = table
        .records()
        .iter()
        .filter_map(|record| {
            let len = record.cells().len();
            if columns.start >= len {
                return None;
            }
            let range = if columns.end < len {
                record.cell_range(columns.start)?.start..record.cell_range(columns.end)?.start
            } else if columns.start > 0 {
                record.cell_range(columns.start - 1)?.end..record.content_end()
            } else {
                record.start()..record.content_end()
            };
            (!range.is_empty()).then(|| TextEdit {
                range,
                text: String::new(),
            })
        })
        .collect();
    coalesce(rope, edits)
}

/// Reorders the rows from `first_row` on into `order`.
///
/// `order` is a permutation of those rows, as [`super::sort_permutation`] returns. Each row
/// keeps its raw text. `None` when nothing moves, `order` is not a permutation, or a row
/// would read differently in its new place (an unclosed quote in the last row).
pub(crate) fn sort_rows(
    table: &Table,
    rope: &Rope,
    order: &[usize],
    first_row: usize,
) -> Option<TextEdit> {
    let count = table.row_count().checked_sub(first_row)?;
    if order.len() != count || order.iter().copied().eq(first_row..table.row_count()) {
        return None;
    }
    let mut seen = vec![false; count];
    for &row in order {
        let slot = seen.get_mut(row.checked_sub(first_row)?)?;
        if std::mem::replace(slot, true) {
            return None;
        }
    }
    let start = table.record(first_row)?.start();
    let end = table.records().last()?.end();
    let mut text = String::with_capacity(end - start);
    for (position, &row) in table.records().iter().skip(first_row).zip(order) {
        let raw = table.record_text(rope, row);
        text.push_str(&raw);
        // Keep each position's line ending, including the final one. A literal CR at
        // the end of a field needs a separate CRLF or the parser consumes it as syntax.
        if position.has_terminator() {
            if position.end() - position.content_end() == 2 || raw.ends_with('\r') {
                text.push('\r');
            }
            text.push('\n');
        }
    }
    // Validate the complete replacement. An unclosed quote can swallow a line break.
    let reread = parse_chunks(std::iter::once(text.as_str()), 0, table.delimiter()).ok()?;
    let same = reread.records.len() == count
        && reread.records.iter().zip(order).all(|(record, &row)| {
            text.get(record.start()..record.content_end())
                == Some(table.record_text(rope, row).as_str())
        });
    if !same {
        return None;
    }
    Some(TextEdit {
        range: start..end,
        text,
    })
}

/// Many edits become one over the range they span, built from the untouched text between
/// them; a few stay as they are.
fn coalesce(rope: &Rope, edits: Vec<TextEdit>) -> Vec<TextEdit> {
    if edits.len() <= MAX_SEPARATE_EDITS {
        return edits;
    }
    let (Some(first), Some(last)) = (edits.first(), edits.last()) else {
        return edits;
    };
    let range = first.range.start..last.range.end;
    let mut text = String::with_capacity(range.len());
    let mut at = range.start;
    for edit in &edits {
        text.push_str(&rope_text(rope, at..edit.range.start));
        text.push_str(&edit.text);
        at = edit.range.end;
    }
    vec![TextEdit { range, text }]
}
