//! The lenient record parser and the [`Table`] of record and cell positions it produces.

use std::borrow::Cow;
use std::ops::Range;

use super::{Delimiter, rope_slice, rope_text};
use creso_core::Rope;

/// Why delimited text could not be read as a table.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum TableError {
    /// One record is longer than 4 GiB (cell offsets are stored in 32 bits).
    #[error("A row of this file is too long to show as a table")]
    RecordTooLong,
}

/// Where one cell sits in its record: the raw bytes, including any quotes, relative to the
/// record's start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CellSpan {
    start: u32,
    end: u32,
    quoted: bool,
}

impl CellSpan {
    /// The raw bytes relative to the record start.
    pub(crate) const fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }

    /// Whether the raw text starts with a quote.
    pub(crate) const fn quoted(self) -> bool {
        self.quoted
    }
}

/// One record (row): its position in the text and its cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Record {
    start: usize,
    /// Length without the line terminator.
    len: usize,
    /// Bytes of the line terminator: 0 (end of text), 1 (`\n`), or 2 (`\r\n`).
    terminator: u8,
    cells: Box<[CellSpan]>,
}

impl Record {
    /// Offset of the first byte.
    pub(crate) const fn start(&self) -> usize {
        self.start
    }

    /// Offset just past the last cell (before the line terminator).
    pub(crate) const fn content_end(&self) -> usize {
        self.start + self.len
    }

    /// Offset just past the line terminator.
    pub(crate) const fn end(&self) -> usize {
        self.start + self.len + self.terminator as usize
    }

    /// Whether a line terminator follows the record.
    pub(crate) const fn has_terminator(&self) -> bool {
        self.terminator > 0
    }

    /// The record's cells (at least one).
    pub(crate) fn cells(&self) -> &[CellSpan] {
        &self.cells
    }

    /// Absolute raw range of cell `column`.
    pub(crate) fn cell_range(&self, column: usize) -> Option<Range<usize>> {
        let span = self.cells.get(column)?;
        let range = span.range();
        Some(self.start + range.start..self.start + range.end)
    }

    pub(super) const fn shift(&mut self, delta: isize) {
        self.start = self.start.saturating_add_signed(delta);
    }
}

/// The records of delimited text and where their cells are. The text itself stays outside
/// (in the editor's rope); values are read from it on demand.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Table {
    pub(super) records: Vec<Record>,
    delimiter: Delimiter,
    columns: usize,
    /// The text ends inside a quoted field that was never closed.
    pub(super) open_quote: bool,
}

impl Table {
    /// Parses all of `rope`.
    ///
    /// # Errors
    /// [`TableError::RecordTooLong`] when a record is longer than 4 GiB.
    pub(crate) fn parse(rope: &Rope, delimiter: Delimiter) -> Result<Self, TableError> {
        let parsed = parse_chunks(rope.chunks(), 0, delimiter)?;
        let mut table = Self {
            records: parsed.records,
            delimiter,
            columns: 0,
            open_quote: parsed.open_quote,
        };
        table.count_columns();
        Ok(table)
    }

    /// Parses a plain string (tests and clipboard text).
    ///
    /// # Errors
    /// [`TableError::RecordTooLong`] when a record is longer than 4 GiB.
    pub(crate) fn parse_str(text: &str, delimiter: Delimiter) -> Result<Self, TableError> {
        Self::parse(&Rope::from_str(text), delimiter)
    }

    pub(crate) const fn delimiter(&self) -> Delimiter {
        self.delimiter
    }

    /// Number of records (rows).
    pub(crate) const fn row_count(&self) -> usize {
        self.records.len()
    }

    /// The largest number of cells in a record.
    pub(crate) const fn column_count(&self) -> usize {
        self.columns
    }

    /// Whether the text ends inside a quoted field that was never closed.
    pub(crate) const fn ends_in_open_quote(&self) -> bool {
        self.open_quote
    }

    pub(crate) fn records(&self) -> &[Record] {
        &self.records
    }

    pub(crate) fn record(&self, row: usize) -> Option<&Record> {
        self.records.get(row)
    }

    /// The value of a cell: quotes removed and `""` unescaped. Missing cells of short rows
    /// are empty.
    pub(crate) fn value(&self, rope: &Rope, row: usize, column: usize) -> String {
        let Some(record) = self.records.get(row) else {
            return String::new();
        };
        let Some((span, range)) = record.cells.get(column).zip(record.cell_range(column)) else {
            return String::new();
        };
        let Some(raw) = rope_slice(rope, range) else {
            return String::new();
        };
        if !span.quoted {
            return raw.to_string();
        }
        let raw: Cow<'_, str> = raw
            .as_str()
            .map_or_else(|| raw.to_string().into(), Cow::from);
        unquote(&raw)
    }

    /// The raw text of a record without its line terminator.
    pub(crate) fn record_text(&self, rope: &Rope, row: usize) -> String {
        self.records.get(row).map_or_else(String::new, |record| {
            rope_text(rope, record.start..record.content_end())
        })
    }

    /// The raw text of one cell, quotes included.
    pub(super) fn raw_cell(&self, rope: &Rope, row: usize, column: usize) -> Option<String> {
        let range = self.records.get(row)?.cell_range(column)?;
        Some(rope_text(rope, range))
    }

    pub(super) fn count_columns(&mut self) {
        self.columns = self
            .records
            .iter()
            .map(|record| record.cells.len())
            .max()
            .unwrap_or(0);
    }
}

/// The value of a quoted raw cell. Text after the closing quote (malformed input) is kept as
/// it is, and an unclosed quote runs to the end of the cell.
pub(super) fn unquote(raw: &str) -> String {
    let inner = raw.strip_prefix('"').unwrap_or(raw);
    let mut value = String::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    let mut in_quotes = true;
    while let Some(ch) = chars.next() {
        if in_quotes && ch == '"' {
            if chars.peek() == Some(&'"') {
                chars.next();
                value.push('"');
            } else {
                in_quotes = false;
            }
        } else {
            value.push(ch);
        }
    }
    value
}

/// What [`parse_chunks`] found.
pub(super) struct Parsed {
    pub(super) records: Vec<Record>,
    /// The text ended inside a quoted field.
    pub(super) open_quote: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    FieldStart,
    Unquoted,
    Quoted,
    /// A quote inside a quoted field: either the closing quote or the first of `""`.
    QuoteInQuoted,
}

struct Parser {
    delimiter: u8,
    state: State,
    /// Absolute offset of the next byte.
    pos: usize,
    prev: u8,
    record_start: usize,
    field_start: usize,
    quoted: bool,
    cells: Vec<CellSpan>,
    records: Vec<Record>,
}

/// Parses text given as chunks, whose first byte sits at absolute offset `base`.
pub(super) fn parse_chunks<'a>(
    chunks: impl Iterator<Item = &'a str>,
    base: usize,
    delimiter: Delimiter,
) -> Result<Parsed, TableError> {
    let mut parser = Parser {
        delimiter: delimiter.byte(),
        state: State::FieldStart,
        pos: base,
        prev: 0,
        record_start: base,
        field_start: base,
        quoted: false,
        cells: Vec::new(),
        records: Vec::new(),
    };
    for chunk in chunks {
        for &byte in chunk.as_bytes() {
            parser.feed(byte)?;
        }
    }
    parser.finish()
}

impl Parser {
    fn feed(&mut self, byte: u8) -> Result<(), TableError> {
        match self.state {
            State::FieldStart if byte == b'"' => {
                self.quoted = true;
                self.state = State::Quoted;
            }
            State::Quoted => {
                if byte == b'"' {
                    self.state = State::QuoteInQuoted;
                }
            }
            State::QuoteInQuoted if byte == b'"' => self.state = State::Quoted,
            _ if byte == self.delimiter => self.end_field(self.pos)?,
            _ if byte == b'\n' => {
                let crlf = self.prev == b'\r' && self.pos > self.field_start;
                let content_end = if crlf { self.pos - 1 } else { self.pos };
                self.end_field(content_end)?;
                self.end_record(content_end, if crlf { 2 } else { 1 });
            }
            // Text after a closing quote stays part of the value (malformed input).
            State::FieldStart | State::QuoteInQuoted => self.state = State::Unquoted,
            State::Unquoted => {}
        }
        self.prev = byte;
        self.pos += 1;
        Ok(())
    }

    fn end_field(&mut self, end: usize) -> Result<(), TableError> {
        let offset = |at: usize| {
            u32::try_from(at - self.record_start).map_err(|_| TableError::RecordTooLong)
        };
        self.cells.push(CellSpan {
            start: offset(self.field_start)?,
            end: offset(end)?,
            quoted: self.quoted,
        });
        self.field_start = self.pos + 1;
        self.quoted = false;
        self.state = State::FieldStart;
        Ok(())
    }

    fn end_record(&mut self, content_end: usize, terminator: u8) {
        self.records.push(Record {
            start: self.record_start,
            len: content_end - self.record_start,
            terminator,
            cells: std::mem::take(&mut self.cells).into_boxed_slice(),
        });
        self.record_start = self.pos + 1;
        self.field_start = self.record_start;
    }

    fn finish(mut self) -> Result<Parsed, TableError> {
        let open_quote = self.state == State::Quoted;
        if self.pos > self.record_start {
            self.end_field(self.pos)?;
            self.end_record(self.pos, 0);
        }
        Ok(Parsed {
            records: self.records,
            open_quote,
        })
    }
}
