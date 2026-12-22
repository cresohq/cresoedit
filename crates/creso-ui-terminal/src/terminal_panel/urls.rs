//! Detect clickable URLs and `file:line[:col]` paths in terminal viewport rows.

use std::ops::Range;
use std::path::{Path, PathBuf};

use creso_core::{DetectedUrl, find_urls};
use creso_ssh::path as ssh_path;
use creso_terminal::{CellLayout, TerminalCellPos, TerminalSnapshot};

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

/// Finds every clickable URL and `file:line[:col]` reference on a terminal row's plain text,
/// addressed by the grid columns `cells` gives the text (a wide glyph covers two).
#[must_use]
pub(super) fn urls_in_row(row_text: &str, cells: &CellLayout) -> Vec<TerminalUrlHit> {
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
    if !cells.is_plain() {
        for hit in &mut hits {
            let (start, end) =
                cells.columns_of_chars(usize::from(hit.start_col), usize::from(hit.end_col));
            hit.start_col = u16::try_from(start).unwrap_or(u16::MAX);
            hit.end_col = u16::try_from(end).unwrap_or(u16::MAX);
        }
    }
    hits
}

/// Returns the link target under `cell` in `snapshot`, if any.
#[must_use]
pub(super) fn link_at_cell(
    snapshot: &TerminalSnapshot,
    cell: TerminalCellPos,
) -> Option<TerminalLinkTarget> {
    let row = snapshot.rows.get(usize::from(cell.row))?;
    urls_in_row(&row.plain_text(), &row.cells)
        .into_iter()
        .find(|hit| hit.contains_col(cell.col))
        .map(|hit| hit.target)
}

/// Resolves a terminal file link to a file on disk, or on the host of an SSH project.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
pub(super) fn resolve_existing_terminal_file(
    raw_path: &str,
    project_root: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(remote) = project_root.and_then(|root| ssh_path::linked(root, raw_path.as_ref())) {
        return creso_projects::entry_exists(&remote).then_some(remote);
    }
    let candidate = resolve_terminal_file_path(raw_path, project_root);
    candidate.is_file().then_some(candidate)
}

/// Resolves a raw terminal file path against `project_root` (preserving absolute paths).
fn resolve_terminal_file_path(raw_path: &str, project_root: Option<&Path>) -> PathBuf {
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
    let (start_col, end_col) = byte_range_to_inclusive_chars(text, &detected.range)?;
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
                    byte_range_to_inclusive_chars(row_text, &(path_start..end))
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
                byte_range_to_inclusive_chars(row_text, &(start..(start + paren_token.len())))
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
                byte_range_to_inclusive_chars(row_text, &(start..tok_end))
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

/// Maps a byte range in a single-line string to inclusive `char` indices (`urls_in_row` turns
/// them into grid columns).
fn byte_range_to_inclusive_chars(text: &str, range: &Range<usize>) -> Option<(u16, u16)> {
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
mod tests;
