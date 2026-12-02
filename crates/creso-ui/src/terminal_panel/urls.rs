//! Detect clickable URLs and `file:line[:col]` paths in terminal viewport rows.

use std::ops::Range;
use std::path::{Path, PathBuf};

use creso_core::{DetectedUrl, find_urls};
use creso_terminal::{TerminalCellPos, TerminalSnapshot};

/// Destination opened when clicking a detected terminal link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TerminalLinkTarget {
    /// Web URL opened in the default browser.
    Url(String),
    /// Source file path + 1-based line/column opened inside CresoEdit.
    File {
        raw_path: String,
        line: usize,
        column: usize,
    },
}

/// A clickable URL or file path on a single terminal row, addressed by inclusive columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TerminalUrlHit {
    /// Inclusive start column (`0` = leftmost).
    pub(super) start_col: u16,
    /// Inclusive end column.
    pub(super) end_col: u16,
    /// Link target (web URL or local file location).
    pub(super) target: TerminalLinkTarget,
}

impl TerminalUrlHit {
    /// Returns `true` when `col` lies inside this hit's column span.
    #[must_use]
    pub(super) const fn contains_col(&self, col: u16) -> bool {
        col >= self.start_col && col <= self.end_col
    }
}

/// Finds every clickable URL and `file:line[:col]` reference on a terminal row's plain text.
#[must_use]
pub(super) fn urls_in_row(row_text: &str) -> Vec<TerminalUrlHit> {
    let mut hits: Vec<TerminalUrlHit> = find_urls(row_text)
        .into_iter()
        .filter_map(|detected| detected_to_hit(row_text, detected))
        .collect();

    for file_hit in find_file_links_in_row(row_text) {
        let overlaps = hits
            .iter()
            .any(|h| file_hit.start_col <= h.end_col && file_hit.end_col >= h.start_col);
        if !overlaps {
            hits.push(file_hit);
        }
    }

    hits.sort_by_key(|h| h.start_col);
    hits
}

/// Returns the link target under `cell` in `snapshot`, if any.
#[must_use]
pub(super) fn link_at_cell(
    snapshot: &TerminalSnapshot,
    cell: TerminalCellPos,
) -> Option<TerminalLinkTarget> {
    let row = snapshot.rows.get(usize::from(cell.row))?;
    urls_in_row(&row.plain_text())
        .into_iter()
        .find(|hit| hit.contains_col(cell.col))
        .map(|hit| hit.target)
}

/// Resolves a raw terminal file path against `project_root` (preserving absolute paths).
#[must_use]
pub(super) fn resolve_terminal_file_path(raw_path: &str, project_root: Option<&Path>) -> PathBuf {
    let clean = raw_path.strip_prefix("./").unwrap_or(raw_path);
    let candidate = Path::new(clean);
    if candidate.is_absolute() {
        candidate.to_path_buf()
    } else if let Some(root) = project_root {
        root.join(candidate)
    } else {
        candidate.to_path_buf()
    }
}

fn detected_to_hit(text: &str, detected: DetectedUrl) -> Option<TerminalUrlHit> {
    let (start_col, end_col) = byte_range_to_inclusive_cols(text, &detected.range)?;
    Some(TerminalUrlHit {
        start_col,
        end_col,
        target: TerminalLinkTarget::Url(detected.open_url),
    })
}

/// Pure syntactic scan (no disk I/O) for `path/file.ext:line[:col]`, `file.php(line)`,
/// and PHP's `in /path/file.php on line 42`.
fn find_file_links_in_row(row_text: &str) -> Vec<TerminalUrlHit> {
    let mut out = Vec::new();

    // Pattern 1: PHP error output `in /path/to/File.php on line 42`.
    let mut search_from = 0usize;
    while let Some(rel) = row_text
        .get(search_from..)
        .and_then(|s| s.find(" on line "))
    {
        let on_line_pos = search_from + rel;
        let digits_start = on_line_pos + " on line ".len();
        if let Some((line_no, digits_len)) =
            parse_leading_usize(row_text.get(digits_start..).unwrap_or(""))
            && line_no > 0
        {
            let before = row_text.get(..on_line_pos).unwrap_or("");
            let path_start = before
                .rfind(|c: char| c.is_whitespace() || matches!(c, '\'' | '"' | '(' | '['))
                .map_or(0, |i| i + 1);
            let raw_path = before.get(path_start..).unwrap_or("").trim();
            if looks_like_source_path(raw_path) {
                let end = digits_start + digits_len;
                if let Some((start_col, end_col)) =
                    byte_range_to_inclusive_cols(row_text, &(path_start..end))
                {
                    out.push(TerminalUrlHit {
                        start_col,
                        end_col,
                        target: TerminalLinkTarget::File {
                            raw_path: raw_path.to_owned(),
                            line: line_no,
                            column: 1,
                        },
                    });
                }
            }
        }
        search_from = digits_start;
    }

    // Pattern 2: whitespace/delimiter-separated tokens `path/File.php:42[:10]` or `File.php(42)`.
    let bytes = row_text.as_bytes();
    let mut idx = 0usize;
    while idx < bytes.len() {
        while idx < bytes.len() && is_token_delimiter(*bytes.get(idx).unwrap_or(&b' ')) {
            idx += 1;
        }
        let start = idx;
        while idx < bytes.len() && !is_token_delimiter(*bytes.get(idx).unwrap_or(&b' ')) {
            idx += 1;
        }
        if start >= idx {
            continue;
        }
        let token = row_text.get(start..idx).unwrap_or("");
        let trimmed_end = token.trim_end_matches([',', ';', '.', ')', ']']);
        let tok_end = start + trimmed_end.len();

        // Keep `file.php(42)` intact if it ended with `)` or `):` (PHP stack traces).
        let paren_token = token.trim_end_matches([',', ';', '.', ':']);
        if let Some((raw_path, line, col)) = parse_paren_file_ref(paren_token)
            && looks_like_source_path(raw_path)
            && let Some((start_col, end_col)) =
                byte_range_to_inclusive_cols(row_text, &(start..(start + paren_token.len())))
        {
            out.push(TerminalUrlHit {
                start_col,
                end_col,
                target: TerminalLinkTarget::File {
                    raw_path: raw_path.to_owned(),
                    line,
                    column: col,
                },
            });
            continue;
        }

        if let Some((raw_path, line, col)) = parse_colon_file_ref(trimmed_end)
            && looks_like_source_path(raw_path)
            && let Some((start_col, end_col)) =
                byte_range_to_inclusive_cols(row_text, &(start..tok_end))
        {
            out.push(TerminalUrlHit {
                start_col,
                end_col,
                target: TerminalLinkTarget::File {
                    raw_path: raw_path.to_owned(),
                    line,
                    column: col,
                },
            });
        }
    }

    out
}

const fn is_token_delimiter(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, b'\'' | b'"' | b'<' | b'>' | b'`')
}

fn parse_leading_usize(s: &str) -> Option<(usize, usize)> {
    let len = s.bytes().take_while(u8::is_ascii_digit).count();
    if len == 0 {
        return None;
    }
    let num = s.get(..len)?.parse::<usize>().ok()?;
    Some((num, len))
}

fn parse_paren_file_ref(token: &str) -> Option<(&str, usize, usize)> {
    let without_close = token.strip_suffix(')')?;
    let (path, inner) = without_close.rsplit_once('(')?;
    let (line, col) = if let Some((l, c)) = inner.split_once(',') {
        (
            l.trim().parse::<usize>().ok()?,
            c.trim().parse::<usize>().ok()?,
        )
    } else {
        (inner.trim().parse::<usize>().ok()?, 1)
    };
    if line == 0 || col == 0 {
        return None;
    }
    Some((path, line, col))
}

fn parse_colon_file_ref(token: &str) -> Option<(&str, usize, usize)> {
    // Strip trailing `:` common in compiler diagnostics (`src/main.rs:12:5:`).
    let clean = token.trim_end_matches(':');
    let (head, last) = clean.rsplit_once(':')?;
    let last_num = last.parse::<usize>().ok()?;
    if last_num == 0 || head.is_empty() {
        return None;
    }
    if let Some((path, line_str)) = head.rsplit_once(':')
        && !path.is_empty()
        && let Ok(line_num) = line_str.parse::<usize>()
        && line_num > 0
    {
        return Some((path, line_num, last_num));
    }
    Some((head, last_num, 1))
}

/// Checks whether `raw` looks like a plausible source file path (extension required, no URL scheme).
fn looks_like_source_path(raw: &str) -> bool {
    if raw.is_empty()
        || raw.contains("://")
        || raw.starts_with("http:")
        || raw.starts_with("https:")
    {
        return false;
    }
    let file_name = raw.rsplit('/').next().unwrap_or(raw);
    let Some((stem, ext)) = file_name.rsplit_once('.') else {
        return false;
    };
    !stem.is_empty()
        && (1..=8).contains(&ext.len())
        && ext.bytes().all(|b| b.is_ascii_alphanumeric())
        && ext.bytes().any(|b| b.is_ascii_alphabetic())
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
    use std::path::{Path, PathBuf};

    use super::{TerminalLinkTarget, link_at_cell, resolve_terminal_file_path, urls_in_row};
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
        assert_eq!(
            http.target,
            TerminalLinkTarget::Url(String::from("https://example.com/x"))
        );
        let www = hits.get(1).ok_or("missing www hit")?;
        assert_eq!(
            www.target,
            TerminalLinkTarget::Url(String::from("https://www.a.test"))
        );
        assert!(www.contains_col(www.start_col));
        assert!(www.contains_col(www.end_col));
        assert!(!www.contains_col(www.end_col.saturating_add(1)));
        Ok(())
    }

    #[test]
    fn resolves_url_and_file_links_under_terminal_cell() {
        let snap = snapshot(
            &[
                "open https://cresohq.com/app now",
                "  --> src/Services/OrderService.php:42:9",
                "#0 /var/www/app/Order.php(18): run()",
                "Fatal error in /var/www/index.php on line 99",
            ],
            80,
        );
        assert_eq!(
            link_at_cell(&snap, TerminalCellPos::new(0, 10)),
            Some(TerminalLinkTarget::Url(String::from(
                "https://cresohq.com/app"
            )))
        );
        assert_eq!(
            link_at_cell(&snap, TerminalCellPos::new(1, 12)),
            Some(TerminalLinkTarget::File {
                raw_path: String::from("src/Services/OrderService.php"),
                line: 42,
                column: 9,
            })
        );
        assert_eq!(
            link_at_cell(&snap, TerminalCellPos::new(2, 10)),
            Some(TerminalLinkTarget::File {
                raw_path: String::from("/var/www/app/Order.php"),
                line: 18,
                column: 1,
            })
        );
        assert_eq!(
            link_at_cell(&snap, TerminalCellPos::new(3, 20)),
            Some(TerminalLinkTarget::File {
                raw_path: String::from("/var/www/index.php"),
                line: 99,
                column: 1,
            })
        );
        assert_eq!(
            resolve_terminal_file_path("src/Order.php", Some(Path::new("/repo"))),
            PathBuf::from("/repo/src/Order.php")
        );
    }

    #[test]
    fn handles_multibyte_prefixes_before_url() -> Result<(), Box<dyn Error>> {
        let text = "café https://ex.test";
        let hits = urls_in_row(text);
        assert_eq!(hits.len(), 1);
        let hit = hits.first().ok_or("missing url hit")?;
        assert_eq!(hit.start_col, 5);
        assert_eq!(
            hit.target,
            TerminalLinkTarget::Url(String::from("https://ex.test"))
        );
        Ok(())
    }
}
