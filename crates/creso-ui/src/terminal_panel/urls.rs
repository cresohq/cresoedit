//! Detect clickable URLs in terminal viewport rows (char-column hit testing).

use std::ops::Range;

use creso_core::{DetectedUrl, find_urls};
use creso_terminal::{TerminalCellPos, TerminalSnapshot};

/// A URL on a single terminal row, addressed by inclusive character columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TerminalUrlHit {
    /// Inclusive start column (`0` = leftmost).
    pub(super) start_col: u16,
    /// Inclusive end column.
    pub(super) end_col: u16,
    /// Absolute URL to open in the system browser.
    pub(super) open_url: String,
}

impl TerminalUrlHit {
    /// Returns `true` when `col` lies inside this URL's column span.
    #[must_use]
    pub(super) const fn contains_col(&self, col: u16) -> bool {
        col >= self.start_col && col <= self.end_col
    }
}

/// Finds every clickable URL on a terminal row's plain text.
#[must_use]
pub(super) fn urls_in_row(row_text: &str) -> Vec<TerminalUrlHit> {
    find_urls(row_text)
        .into_iter()
        .filter_map(|detected| detected_to_hit(row_text, detected))
        .collect()
}

/// Returns the absolute URL under `cell` in `snapshot`, if any.
#[must_use]
pub(super) fn url_at_cell(snapshot: &TerminalSnapshot, cell: TerminalCellPos) -> Option<String> {
    let row = snapshot.rows.get(usize::from(cell.row))?;
    urls_in_row(&row.plain_text())
        .into_iter()
        .find(|hit| hit.contains_col(cell.col))
        .map(|hit| hit.open_url)
}

fn detected_to_hit(text: &str, detected: DetectedUrl) -> Option<TerminalUrlHit> {
    let (start_col, end_col) = byte_range_to_inclusive_cols(text, &detected.range)?;
    Some(TerminalUrlHit {
        start_col,
        end_col,
        open_url: detected.open_url,
    })
}

/// Maps a byte range in a single-line string to inclusive character columns.
fn byte_range_to_inclusive_cols(text: &str, range: &Range<usize>) -> Option<(u16, u16)> {
    if range.start >= range.end || range.end > text.len() {
        return None;
    }
    if !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
        return None;
    }
    let start = u16::try_from(text.get(..range.start)?.chars().count()).ok()?;
    let end_exclusive = text.get(..range.end)?.chars().count();
    if end_exclusive == 0 {
        return None;
    }
    let end = u16::try_from(end_exclusive.saturating_sub(1)).ok()?;
    if start > end {
        None
    } else {
        Some((start, end))
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::{url_at_cell, urls_in_row};
    use creso_terminal::{
        TerminalCellPos, TerminalColor, TerminalRow, TerminalSnapshot, TerminalSpan,
        TerminalTextStyle,
    };

    fn span(text: &str) -> TerminalSpan {
        TerminalSpan {
            text: text.to_owned(),
            fg: TerminalColor::Default,
            bg: TerminalColor::Default,
            text_style: TerminalTextStyle::default(),
            inverse: false,
        }
    }

    fn snapshot(rows: &[&str], cols: u16) -> TerminalSnapshot {
        TerminalSnapshot {
            rows: rows
                .iter()
                .map(|text| TerminalRow {
                    spans: vec![span(text)],
                })
                .collect(),
            num_rows: u16::try_from(rows.len()).unwrap_or(0),
            num_cols: cols,
            cursor_row: 0,
            cursor_col: 0,
            cursor_visible: false,
            title: String::new(),
            scrollback_offset: 0,
            is_alive: true,
            revision: 1,
        }
    }

    #[test]
    fn maps_bare_http_and_www_urls_to_columns() -> Result<(), Box<dyn Error>> {
        let text = "see https://example.com/x and www.a.test!";
        let hits = urls_in_row(text);
        assert_eq!(hits.len(), 2);
        let http = hits.first().ok_or("missing http hit")?;
        assert_eq!(http.open_url, "https://example.com/x");
        let http_cols: String = text
            .chars()
            .skip(usize::from(http.start_col))
            .take(usize::from(
                http.end_col
                    .saturating_sub(http.start_col)
                    .saturating_add(1),
            ))
            .collect();
        assert_eq!(http_cols, "https://example.com/x");
        let www = hits.get(1).ok_or("missing www hit")?;
        assert_eq!(www.open_url, "https://www.a.test");
        assert!(www.contains_col(www.start_col));
        assert!(www.contains_col(www.end_col));
        assert!(!www.contains_col(www.end_col.saturating_add(1)));
        Ok(())
    }

    #[test]
    fn resolves_url_under_terminal_cell() {
        let snap = snapshot(&["open https://cresohq.com/app now", "plain"], 40);
        assert_eq!(
            url_at_cell(&snap, TerminalCellPos::new(0, 10)).as_deref(),
            Some("https://cresohq.com/app")
        );
        assert_eq!(url_at_cell(&snap, TerminalCellPos::new(0, 0)), None);
        assert_eq!(url_at_cell(&snap, TerminalCellPos::new(1, 0)), None);
    }

    #[test]
    fn handles_multibyte_prefixes_before_url() -> Result<(), Box<dyn Error>> {
        let text = "café https://ex.test";
        let hits = urls_in_row(text);
        assert_eq!(hits.len(), 1);
        let hit = hits.first().ok_or("missing url hit")?;
        // "café " is 5 chars → URL starts at column 5.
        assert_eq!(hit.start_col, 5);
        assert_eq!(hit.open_url, "https://ex.test");
        Ok(())
    }
}
