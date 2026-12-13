//! Delimited text (CSV, TSV) as a table of rows and cells, for the Creso Tables grid.
//!
//! The text stays the single source of truth: a [`Table`] only records where each record and
//! cell sits in the text ([`Record`], [`parse::CellSpan`]), and every grid edit becomes a [`TextEdit`]
//! that is applied to the text buffer. Cells that were not edited keep their exact bytes, so
//! quoting style, leading zeros, long IDs, and formula-like text survive a save untouched.
//!
//! Parsing is lenient and never drops a byte: stray quotes stay part of the value, a quoted
//! field that is never closed runs to the end of the text, and rows may have any number of
//! cells. [`Table::patch`] follows edits by parsing only the records they touched.

mod detect;
mod edit;
mod encode;
mod parse;
mod patch;
mod query;
#[cfg(test)]
mod tests;

use std::ops::Range;
use std::path::Path;

pub(crate) use detect::{detect_delimiter, detect_header};
pub(crate) use edit::{
    CellChanges, TextEdit, delete_columns, delete_rows, insert_column, insert_rows, set_cells,
    sort_rows,
};
pub(crate) use encode::{block_to_tsv, parse_clipboard};
pub(crate) use parse::{Record, Table};
pub(crate) use query::{SortOrder, filter_rows, find_cell, sort_permutation};

use creso_core::Rope;

/// Largest text (in bytes) that one [`Table::patch`] step parses again on the caller's
/// thread. Larger changes ask for a full parse, which callers run off the UI thread.
pub(crate) const MAX_PATCH_BYTES: usize = 256 * 1024;

/// The character that separates cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum Delimiter {
    #[default]
    Comma,
    Semicolon,
    Tab,
    Pipe,
}

impl Delimiter {
    /// Every delimiter the table view offers, in menu order.
    pub(crate) const ALL: [Self; 4] = [Self::Comma, Self::Semicolon, Self::Tab, Self::Pipe];

    /// The delimiter as a byte (always ASCII).
    pub(crate) const fn byte(self) -> u8 {
        match self {
            Self::Comma => b',',
            Self::Semicolon => b';',
            Self::Tab => b'\t',
            Self::Pipe => b'|',
        }
    }

    /// The delimiter as a character.
    pub(crate) const fn as_char(self) -> char {
        self.byte() as char
    }

    /// The name shown in the delimiter menu.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Comma => "Comma",
            Self::Semicolon => "Semicolon",
            Self::Tab => "Tab",
            Self::Pipe => "Pipe",
        }
    }
}

/// Whether `path` names a delimited text file the table view opens (`.csv`, `.tsv`, `.tab`).
#[cfg(test)]
pub(crate) fn is_delimited_path(path: &Path) -> bool {
    extension(path).is_some_and(|ext| matches!(ext.as_str(), "csv" | "tsv" | "tab"))
}

/// The delimiter the file name implies: tabs for `.tsv` and `.tab`.
pub(crate) fn path_delimiter(path: &Path) -> Option<Delimiter> {
    extension(path)
        .is_some_and(|ext| matches!(ext.as_str(), "tsv" | "tab"))
        .then_some(Delimiter::Tab)
}

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
}

/// The slice of `rope` in `range`, or `None` when the range is out of bounds or splits a
/// character (ropey panics on both).
pub(crate) fn rope_slice(rope: &Rope, range: Range<usize>) -> Option<ropey::RopeSlice<'_>> {
    let valid = range.start <= range.end
        && range.end <= rope.len()
        && rope.is_char_boundary(range.start)
        && rope.is_char_boundary(range.end);
    if !valid {
        return None;
    }
    rope.try_slice(range).ok()
}

/// The text of `rope` in `range` (empty when the range is invalid).
pub(crate) fn rope_text(rope: &Rope, range: Range<usize>) -> String {
    rope_slice(rope, range).map_or_else(String::new, |slice| slice.to_string())
}
