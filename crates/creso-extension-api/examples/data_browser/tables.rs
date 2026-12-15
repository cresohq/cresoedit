//! The two synthetic tables that the grid editor shows and the `query` panel searches.

use crate::{RECORDS, STATES, matching, state};

/// Tables of a `.browse` file, in toolbar order.
pub(crate) const NAMES: [&str; 2] = ["records", "states"];

/// Column titles and widths of `table`.
pub(crate) fn columns(table: &str) -> Option<&'static [(&'static str, u16)]> {
    match table {
        "records" => Some(&[("Id", 10), ("Title", 20), ("State", 10)]),
        "states" => Some(&[("State", 10), ("Records", 10)]),
        _ => None,
    }
}

/// Rows in `table`.
pub(crate) fn count(table: &str) -> u64 {
    match table {
        "records" => RECORDS,
        "states" => STATES.len() as u64,
        _ => 0,
    }
}

/// The cells of row `index`.
pub(crate) fn row(table: &str, index: u64) -> Option<Vec<String>> {
    match table {
        "records" if index < RECORDS => Some(record(index)),
        "states" => {
            let name = STATES.get(usize::try_from(index).ok()?)?;
            Some(vec![(*name).to_owned(), (RECORDS / 5).to_string()])
        }
        _ => None,
    }
}

fn record(number: u64) -> Vec<String> {
    vec![
        number.to_string(),
        format!("Record {number:07}"),
        STATES
            .get(state(number))
            .copied()
            .unwrap_or_default()
            .into(),
    ]
}

/// The first `limit` rows of `table` whose id or state contains `filter`.
pub(crate) fn query(table: &str, filter: &str, limit: usize) -> Option<Vec<Vec<String>>> {
    match table {
        "records" => Some(
            matching(filter, false)
                .take(limit)
                .map(record)
                .collect::<Vec<_>>(),
        ),
        "states" => Some(
            (0..count(table))
                .filter_map(|index| row(table, index))
                .filter(|cells| cells.iter().any(|cell| cell.contains(filter)))
                .take(limit)
                .collect(),
        ),
        _ => None,
    }
}
