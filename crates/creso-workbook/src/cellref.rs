//! A1-style cell references and ranges (0-based rows and columns inside the crate).

use std::fmt::Write as _;

/// Excel's last row (1,048,576 rows) as a 0-based index.
pub const MAX_ROW: u32 = 1_048_575;
/// Excel's last column (XFD) as a 0-based index.
pub const MAX_COLUMN: u32 = 16_383;

/// Spreadsheet name of column `index`: A … Z, AA, AB, ….
pub fn column_name(index: u32) -> String {
    let mut name = Vec::new();
    let mut rest = u64::from(index) + 1;
    while rest > 0 {
        let digit = u8::try_from((rest - 1) % 26).unwrap_or(0);
        name.push(b'A' + digit);
        rest = (rest - 1) / 26;
    }
    name.reverse();
    String::from_utf8(name).unwrap_or_default()
}

/// The address of a cell (`B3` for row 2, column 1).
pub fn cell_name(row: u32, column: u32) -> String {
    let mut name = column_name(column);
    let _ = write!(name, "{}", u64::from(row) + 1);
    name
}

/// Parses `B3` or `$B$3` into (row, column).
pub fn parse_cell(text: &str) -> Option<(u32, u32)> {
    let text = text.trim();
    let bytes = text.as_bytes();
    let mut index = 0;
    if bytes.first() == Some(&b'$') {
        index += 1;
    }
    let mut column: u64 = 0;
    let letters_start = index;
    while let Some(byte) = bytes.get(index).filter(|byte| byte.is_ascii_alphabetic()) {
        column = column * 26 + u64::from(byte.to_ascii_uppercase() - b'A' + 1);
        if column > u64::from(MAX_COLUMN) + 1 {
            return None;
        }
        index += 1;
    }
    if index == letters_start {
        return None;
    }
    if bytes.get(index) == Some(&b'$') {
        index += 1;
    }
    let digits = text.get(index..)?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let row: u64 = digits.parse().ok()?;
    if row == 0 || row > u64::from(MAX_ROW) + 1 {
        return None;
    }
    Some((
        u32::try_from(row - 1).ok()?,
        u32::try_from(column - 1).ok()?,
    ))
}

/// A block of cells: rows `top..=bottom`, columns `left..=right`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRange {
    pub top: u32,
    pub left: u32,
    pub bottom: u32,
    pub right: u32,
}

impl CellRange {
    /// Parses `A1:C3` or a single cell `B2`.
    pub fn parse(text: &str) -> Option<Self> {
        let (first, last) = text.split_once(':').unwrap_or((text, text));
        let (top, left) = parse_cell(first)?;
        let (bottom, right) = parse_cell(last)?;
        Some(Self {
            top: top.min(bottom),
            left: left.min(right),
            bottom: top.max(bottom),
            right: left.max(right),
        })
    }

    /// Parses a space-separated list of ranges (`sqref`), skipping parts it cannot read.
    pub fn parse_list(text: &str) -> Vec<Self> {
        text.split_ascii_whitespace()
            .filter_map(Self::parse)
            .collect()
    }

    pub const fn contains(&self, row: u32, column: u32) -> bool {
        row >= self.top && row <= self.bottom && column >= self.left && column <= self.right
    }

    /// The range as `A1:C3` (or `A1` for one cell).
    pub fn name(&self) -> String {
        let first = cell_name(self.top, self.left);
        if self.top == self.bottom && self.left == self.right {
            first
        } else {
            format!("{first}:{}", cell_name(self.bottom, self.right))
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn names_and_parses_cells() {
        assert_eq!(column_name(0), "A");
        assert_eq!(column_name(25), "Z");
        assert_eq!(column_name(26), "AA");
        assert_eq!(column_name(MAX_COLUMN), "XFD");
        assert_eq!(cell_name(2, 1), "B3");
        assert_eq!(parse_cell("B3"), Some((2, 1)));
        assert_eq!(parse_cell("$AA$10"), Some((9, 26)));
        assert_eq!(parse_cell("A0"), None);
        assert_eq!(parse_cell("XFE1"), None);
        assert_eq!(parse_cell("A1048577"), None);
        assert_eq!(parse_cell("12"), None);
        assert_eq!(parse_cell("A1B"), None);
    }

    #[test]
    fn parses_ranges_and_lists() {
        let range = CellRange::parse("C3:A1");
        assert_eq!(
            range,
            Some(CellRange {
                top: 0,
                left: 0,
                bottom: 2,
                right: 2
            })
        );
        assert!(range.is_some_and(|range| range.contains(1, 1) && !range.contains(3, 0)));
        assert_eq!(CellRange::parse_list("A1 B2:C3 junk").len(), 2);
        assert_eq!(
            CellRange::parse("B2").map(|range| range.name()),
            Some("B2".into())
        );
    }

    proptest! {
        #[test]
        fn cell_names_round_trip(row in 0..=MAX_ROW, column in 0..=MAX_COLUMN) {
            prop_assert_eq!(parse_cell(&cell_name(row, column)), Some((row, column)));
        }
    }
}
