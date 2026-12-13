//! Guessing the delimiter and whether the first row holds column names.

use std::collections::HashSet;

use super::parse::parse_chunks;
use super::query::parse_number;
use super::{Delimiter, Table, rope_slice};
use creso_core::Rope;

/// How much of the text the delimiter guess reads.
const SAMPLE_BYTES: usize = 64 * 1024;
/// How many records the guesses look at.
const SAMPLE_RECORDS: usize = 100;

/// Guesses the delimiter from the start of the text.
///
/// The guess is the delimiter that splits the most records into the same number (at least
/// two) of cells; quoted fields count as one cell. `hint` (the file extension's delimiter)
/// wins whenever it splits records at all, and is the fallback when no delimiter does.
pub(crate) fn detect_delimiter(rope: &Rope, hint: Option<Delimiter>) -> Delimiter {
    let Some(sample) = sample(rope) else {
        return hint.unwrap_or_default();
    };
    let truncated = sample.len() < rope.len();
    let mut best: Option<((usize, usize), Delimiter)> = None;
    let candidates = hint.into_iter().chain(Delimiter::ALL);
    for delimiter in candidates {
        let Some(score) = score(&sample, truncated, delimiter) else {
            continue;
        };
        if hint == Some(delimiter) {
            return delimiter;
        }
        if best.is_none_or(|(top, _)| score > top) {
            best = Some((score, delimiter));
        }
    }
    best.map_or_else(|| hint.unwrap_or_default(), |(_, delimiter)| delimiter)
}

/// The start of the text, cut at a character boundary.
fn sample(rope: &Rope) -> Option<String> {
    let mut end = rope.len().min(SAMPLE_BYTES);
    while end > 0 && !rope.is_char_boundary(end) {
        end -= 1;
    }
    let text = rope_slice(rope, 0..end)?.to_string();
    (!text.is_empty()).then_some(text)
}

/// (Share of records with the most common cell count in ‰, that count), or `None` when the
/// delimiter does not split records.
fn score(sample: &str, truncated: bool, delimiter: Delimiter) -> Option<(usize, usize)> {
    let parsed = parse_chunks(std::iter::once(sample), 0, delimiter).ok()?;
    let mut records = parsed.records;
    if truncated {
        // The last record may be cut off.
        records.pop();
    }
    let counts: Vec<usize> = records
        .iter()
        .filter(|record| record.content_end() > record.start())
        .take(SAMPLE_RECORDS)
        .map(|record| record.cells().len())
        .collect();
    let mut tally: Vec<(usize, usize)> = Vec::new();
    for &count in &counts {
        match tally.iter_mut().find(|(cells, _)| *cells == count) {
            Some((_, seen)) => *seen += 1,
            None => tally.push((count, 1)),
        }
    }
    let (cells, seen) = tally
        .into_iter()
        .max_by_key(|&(cells, seen)| (seen, cells))?;
    (cells >= 2).then(|| (seen * 1000 / counts.len().max(1), cells))
}

/// Guesses whether the first row names the columns: it has at least one data row after it,
/// and its cells are non-empty, unique, and not numbers.
pub(crate) fn detect_header(table: &Table, rope: &Rope) -> bool {
    if table.row_count() < 2 {
        return false;
    }
    let Some(first) = table.record(0) else {
        return false;
    };
    let mut seen = HashSet::new();
    (0..first.cells().len()).all(|column| {
        let value = table.value(rope, 0, column);
        let name = value.trim();
        !name.is_empty() && parse_number(name).is_none() && seen.insert(name.to_owned())
    })
}
