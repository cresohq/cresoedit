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

/// The ranges between the separators for which `is_separator` holds, outside quotes.
fn split(text: &str, is_separator: impl Fn(u8) -> bool) -> Vec<Range<usize>> {
    let mut parts = Vec::new();
    let (mut start, mut quoted) = (0, false);
    for (at, byte) in text.bytes().enumerate() {
        if byte == b'"' {
            quoted = !quoted;
        } else if !quoted && is_separator(byte) {
            parts.push(start..at);
            start = at + 1;
        }
    }
    parts.push(start..text.len());
    parts
}

/// The cells of one record, as they are written in the file.
fn cells(record: &str) -> impl Iterator<Item = &str> {
    split(record, |byte| byte == b',')
        .into_iter()
        .map(|range| record.get(range).unwrap_or_default())
}

/// The value of a cell as it is written in the file.
fn decode(cell: &str) -> String {
    cell.strip_prefix('"')
        .and_then(|cell| cell.strip_suffix('"'))
        .map_or_else(|| cell.to_owned(), |inner| inner.replace("\"\"", "\""))
}

fn encode(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

impl Table {
    pub(crate) fn parse(text: String) -> Self {
        let mut records = split(&text, |byte| byte == b'\n');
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
            .map(|record| cells(record).count())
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
        cells(self.record(row)).map(decode)
    }

    pub(crate) fn value(&self, row: usize, column: usize) -> String {
        self.values(row).nth(column).unwrap_or_default()
    }

    /// The replacement that sets the cells of record `row` from `column` on to `values`.
    pub(crate) fn set(
        &self,
        row: usize,
        column: usize,
        values: &[&str],
    ) -> Option<(Range<usize>, String)> {
        let range = self.records.get(row)?.clone();
        let mut parts: Vec<String> = cells(self.record(row)).map(str::to_owned).collect();
        parts.resize(parts.len().max(column + values.len()), String::new());
        for (part, value) in parts.iter_mut().skip(column).zip(values) {
            *part = encode(value);
        }
        Some((range, parts.join(",")))
    }

    /// The replacement that adds an empty record below `row`.
    pub(crate) fn insert_below(&self, row: usize) -> (Range<usize>, String) {
        let end = self.records.get(row).map_or(self.text.len(), |r| r.end);
        (end..end, format!("\n{}", ",".repeat(self.columns - 1)))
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
