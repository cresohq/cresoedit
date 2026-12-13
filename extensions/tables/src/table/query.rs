//! Sorting, filtering, and searching rows. These read every row, so callers run them off the
//! UI thread on a rope snapshot.

use std::cmp::Ordering;

use super::Table;
use creso_core::Rope;

/// Direction of a column sort.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SortOrder {
    Ascending,
    Descending,
}

/// A value read as a number for sorting: optional sign, digits, and one `.` or `,` decimal
/// separator. The text itself is never changed.
pub(super) fn parse_number(value: &str) -> Option<f64> {
    let trimmed = value.trim();
    let digits = trimmed.strip_prefix(['-', '+']).unwrap_or(trimmed);
    let mut separators = 0;
    let plain = !digits.is_empty()
        && digits.bytes().all(|byte| {
            if byte == b'.' || byte == b',' {
                separators += 1;
                true
            } else {
                byte.is_ascii_digit()
            }
        })
        && separators <= 1
        && digits.bytes().any(|byte| byte.is_ascii_digit());
    if !plain {
        return None;
    }
    trimmed
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())
}

/// Orders two values: numbers by size and before text, text without regard to case, and
/// empty values last.
pub(crate) fn compare_values(left: &str, right: &str) -> Ordering {
    match (left.is_empty(), right.is_empty()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        (false, false) => {}
    }
    match (parse_number(left), parse_number(right)) {
        (Some(a), Some(b)) => a.total_cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => left
            .to_lowercase()
            .cmp(&right.to_lowercase())
            .then_with(|| left.cmp(right)),
    }
}

/// The rows from `first_row` on in their new order after sorting by `column`. Equal values
/// keep their order, and empty values stay last in both directions.
pub(crate) fn sort_permutation(
    table: &Table,
    rope: &Rope,
    column: usize,
    order: SortOrder,
    first_row: usize,
) -> Vec<usize> {
    let mut keyed: Vec<(usize, String)> = (first_row..table.row_count())
        .map(|row| (row, table.value(rope, row, column)))
        .collect();
    keyed.sort_by(|(_, left), (_, right)| {
        let ordering = compare_values(left, right);
        if order == SortOrder::Ascending || left.is_empty() || right.is_empty() {
            ordering
        } else {
            ordering.reverse()
        }
    });
    keyed.into_iter().map(|(row, _)| row).collect()
}

/// Whether any cell of `row` contains `needle` (already lowercase).
fn row_matches(table: &Table, rope: &Rope, row: usize, needle: &str) -> bool {
    let cells = table.record(row).map_or(0, |record| record.cells().len());
    (0..cells).any(|column| {
        table
            .value(rope, row, column)
            .to_lowercase()
            .contains(needle)
    })
}

/// The rows from `first_row` on that contain `query` in any cell, ignoring case. An empty
/// query keeps every row. Hidden rows stay in the text; this only decides what is shown.
pub(crate) fn filter_rows(table: &Table, rope: &Rope, query: &str, first_row: usize) -> Vec<usize> {
    let needle = query.to_lowercase();
    (first_row..table.row_count())
        .filter(|&row| needle.is_empty() || row_matches(table, rope, row, &needle))
        .collect()
}

/// The next cell (reading order, wrapping around) among `rows` that contains `query`.
///
/// Case is ignored unless `match_case`. The search starts after (or, backwards, before) the
/// cell at position `from` = (index into `rows`, column). Returns (index into `rows`, column).
pub(crate) fn find_cell(
    table: &Table,
    rope: &Rope,
    query: &str,
    match_case: bool,
    rows: &[usize],
    from: (usize, usize),
    forward: bool,
) -> Option<(usize, usize)> {
    let fold = |text: String| {
        if match_case {
            text
        } else {
            text.to_lowercase()
        }
    };
    let needle = fold(query.to_owned());
    let columns = table.column_count();
    if needle.is_empty() || rows.is_empty() || columns == 0 {
        return None;
    }
    let total = rows.len().checked_mul(columns)?;
    let start = from.0.min(rows.len() - 1) * columns + from.1.min(columns - 1);
    (1..=total).find_map(|step| {
        let position = if forward {
            (start + step) % total
        } else {
            (start + total - step % total) % total
        };
        let (index, column) = (position / columns, position % columns);
        let row = *rows.get(index)?;
        fold(table.value(rope, row, column))
            .contains(&needle)
            .then_some((index, column))
    })
}
