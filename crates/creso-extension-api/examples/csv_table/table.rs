//! CSV text and where its records are. The text is the only copy of the data: a cell is cut out
//! of it when it is needed, and cells nobody edits keep their exact bytes.

use std::ops::Range;

/// The text of the file and the byte range of every record, without line breaks.
#[derive(Debug)]
pub(crate) struct Table {
    text: String,
    records: Vec<Range<usize>>,
    columns: usize,
}

impl Default for Table {
    fn default() -> Self {
        Self::parse(String::new())
    }
}

/// The parts of `text` between the bytes `at`. Quotes protect them, but only around a whole
/// cell: in `5" pipe` the quote is part of the value. `cell` separates the cells.
fn split(text: &str, cell: u8, at: u8) -> Vec<Range<usize>> {
    let mut parts = Vec::new();
    let (mut start, mut quoted) = (0, false);
    // Whether a quote here opens a cell, or goes on with one after `""`.
    let mut opens = true;
    for (index, byte) in text.bytes().enumerate() {
        if quoted {
            quoted = byte != b'"';
            opens = !quoted;
            continue;
        }
        if byte == at {
            parts.push(start..index);
            start = index + 1;
        }
        quoted = opens && byte == b'"';
        opens = byte == cell || byte == b'\n';
    }
    parts.push(start..text.len());
    parts
}

/// The cells of one record, as they are written in the file.
fn cells(record: &str, cell: u8) -> impl Iterator<Item = &str> {
    split(record, cell, cell)
        .into_iter()
        .map(|range| record.get(range).unwrap_or_default())
}

/// Copied cells as other programs write them: tabs between cells, and quotes where needed.
pub(crate) fn to_clipboard(rows: &[Vec<String>]) -> String {
    let row = |row: &Vec<String>| {
        let cells: Vec<_> = row.iter().map(|value| encode(value, '\t')).collect();
        cells.join("\t")
    };
    rows.iter().map(row).collect::<Vec<_>>().join("\n")
}

pub(crate) fn from_clipboard(text: &str) -> Vec<Vec<String>> {
    let text = text.strip_suffix('\n').unwrap_or(text);
    split(text, b'\t', b'\n')
        .into_iter()
        .filter_map(|range| text.get(range))
        .map(|row| {
            let row = row.strip_suffix('\r').unwrap_or(row);
            cells(row, b'\t').map(decode).collect()
        })
        .collect()
}

/// The value of a cell as it is written in the file.
fn decode(cell: &str) -> String {
    cell.strip_prefix('"')
        .and_then(|cell| cell.strip_suffix('"'))
        .map_or_else(|| cell.to_owned(), |inner| inner.replace("\"\"", "\""))
}

fn encode(value: &str, separator: char) -> String {
    if value.contains([separator, '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

impl Table {
    pub(crate) fn parse(text: String) -> Self {
        let mut records = split(&text, b',', b'\n');
        // A line break at the end ends the last record. It does not start another one.
        if records.len() > 1 && records.last().is_some_and(Range::is_empty) {
            records.pop();
        }
        for record in &mut records {
            if text.get(record.clone()).is_some_and(|r| r.ends_with('\r')) {
                record.end -= 1;
            }
        }
        let columns = records
            .iter()
            .filter_map(|record| text.get(record.clone()))
            .map(|record| cells(record, b',').count())
            .max()
            .unwrap_or(1);
        Self {
            text,
            records,
            columns,
        }
    }

    /// Text that is not complete yet, without records.
    pub(crate) const fn unparsed(text: String) -> Self {
        Self {
            text,
            records: Vec::new(),
            columns: 1,
        }
    }

    pub(crate) fn into_text(self) -> String {
        self.text
    }

    pub(crate) const fn len(&self) -> usize {
        self.records.len()
    }

    pub(crate) const fn columns(&self) -> usize {
        self.columns
    }

    fn record(&self, row: usize) -> &str {
        self.records
            .get(row)
            .and_then(|range| self.text.get(range.clone()))
            .unwrap_or_default()
    }

    /// The values of record `row`.
    pub(crate) fn values(&self, row: usize) -> impl Iterator<Item = String> {
        cells(self.record(row), b',').map(decode)
    }

    pub(crate) fn value(&self, row: usize, column: usize) -> String {
        self.values(row).nth(column).unwrap_or_default()
    }

    /// The replacement that sets the cells of record `row` from `column` on to `values`. Empty
    /// values behind the last cell of a short record add nothing.
    pub(crate) fn set(
        &self,
        row: usize,
        column: usize,
        values: &[String],
    ) -> Option<(Range<usize>, String)> {
        let range = self.records.get(row)?.clone();
        let mut parts: Vec<String> = cells(self.record(row), b',').map(str::to_owned).collect();
        let before = parts.len();
        parts.resize(parts.len().max(column + values.len()), String::new());
        for (part, value) in parts.iter_mut().skip(column).zip(values) {
            *part = encode(value, ',');
        }
        while parts.len() > before && parts.last().is_some_and(String::is_empty) {
            parts.pop();
        }
        Some((range, parts.join(",")))
    }

    pub(crate) fn differs(&self, range: &Range<usize>, text: &str) -> bool {
        self.text.get(range.clone()) != Some(text)
    }

    /// The replacement that adds an empty record below `row`.
    pub(crate) fn insert_below(&self, row: usize) -> (Range<usize>, String) {
        let end = self.records.get(row).map_or(self.text.len(), |r| r.end);
        let mut text = format!("\n{}", ",".repeat(self.columns - 1));
        if text == "\n" && end == self.text.len() {
            // One line break at the end only ends the record before.
            text.push('\n');
        }
        (end..end, text)
    }

    /// Follows a change inside one record without parsing the file again, and returns the
    /// record. `None` when more than that can have changed: nothing happened then.
    pub(crate) fn patch(&mut self, range: &Range<usize>, new: &str) -> Option<usize> {
        let row = self
            .records
            .partition_point(|record| record.start <= range.start)
            .checked_sub(1)?;
        let record = self.records.get(row)?.clone();
        let old = self.text.get(range.clone())?;
        if range.end > record.end || old.contains('"') || new.contains(['"', '\n', '\r']) {
            return None;
        }
        // The number of cells stays the same, so the layout does too.
        if old.matches(',').count() != new.matches(',').count() {
            return None;
        }
        // An empty last record is none: the line break before it ends the file.
        let emptied = record.len() + new.len() == range.len();
        if emptied && row > 0 && record.end == self.text.len() {
            return None;
        }
        let moved = |at: usize| at - range.len() + new.len();
        self.text.replace_range(range.clone(), new);
        if let Some(record) = self.records.get_mut(row) {
            record.end = moved(record.end);
        }
        for record in self.records.iter_mut().skip(row + 1) {
            *record = moved(record.start)..moved(record.end);
        }
        Some(row)
    }
}
