//! Byte search over a snapshot, read in chunks that overlap so matches across page and chunk
//! boundaries are found.

use std::sync::atomic::{AtomicBool, Ordering};

use super::{HexError, HexSnapshot};

/// Longest search query in bytes.
pub(crate) const MAX_NEEDLE: usize = 1024;

/// Bytes read per search step (plus the overlap).
const CHUNK: u64 = 1024 * 1024;

/// What to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SearchQuery {
    /// The bytes (1 to [`MAX_NEEDLE`]).
    pub(crate) needle: Vec<u8>,
    /// Compare ASCII letters without case (text queries with Match case off).
    pub(crate) ignore_ascii_case: bool,
}

impl SearchQuery {
    fn matches_at(&self, haystack: &[u8], at: usize) -> bool {
        let Some(window) = haystack.get(at..at + self.needle.len()) else {
            return false;
        };
        if self.ignore_ascii_case {
            window.eq_ignore_ascii_case(&self.needle)
        } else {
            window == self.needle.as_slice()
        }
    }
}

/// Finds the next match after `from` (forward) or the previous one before it (backward).
///
/// The search wraps around the end. A match exactly at `from` counts only when searching
/// forward with `include_from`. Returns `Ok(None)` when there is no match or `cancel` was set.
/// Blocking.
///
/// # Errors
/// Fails when the file cannot be read.
pub(crate) fn find(
    snapshot: &HexSnapshot,
    query: &SearchQuery,
    from: u64,
    forward: bool,
    include_from: bool,
    cancel: &AtomicBool,
) -> Result<Option<u64>, HexError> {
    let len = snapshot.len();
    let width = query.needle.len() as u64;
    if query.needle.is_empty() || query.needle.len() > MAX_NEEDLE || width > len {
        return Ok(None);
    }
    // Matches can start at 0..=last.
    let last = len - width;
    let from = from.min(last + 1);
    if forward {
        let start = if include_from { from } else { from + 1 };
        if let Some(found) = scan_forward(snapshot, query, start, last + 1, cancel)? {
            return Ok(Some(found));
        }
        scan_forward(snapshot, query, 0, start.min(last + 1), cancel)
    } else {
        if let Some(found) = scan_backward(snapshot, query, 0, from, cancel)? {
            return Ok(Some(found));
        }
        scan_backward(snapshot, query, from, last + 1, cancel)
    }
}

/// The first match starting in `start..end`.
fn scan_forward(
    snapshot: &HexSnapshot,
    query: &SearchQuery,
    start: u64,
    end: u64,
    cancel: &AtomicBool,
) -> Result<Option<u64>, HexError> {
    let mut position = start;
    while position < end {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let starts = (end - position).min(CHUNK);
        let buf = read_window(snapshot, query, position, starts)?;
        let found =
            (0..usize::try_from(starts).unwrap_or(0)).find(|&at| query.matches_at(&buf, at));
        if let Some(at) = found {
            return Ok(Some(position + at as u64));
        }
        position += starts;
    }
    Ok(None)
}

/// The last match starting in `start..end`.
fn scan_backward(
    snapshot: &HexSnapshot,
    query: &SearchQuery,
    start: u64,
    end: u64,
    cancel: &AtomicBool,
) -> Result<Option<u64>, HexError> {
    let mut window_end = end;
    while window_end > start {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let starts = (window_end - start).min(CHUNK);
        let position = window_end - starts;
        let buf = read_window(snapshot, query, position, starts)?;
        let found = (0..usize::try_from(starts).unwrap_or(0))
            .rev()
            .find(|&at| query.matches_at(&buf, at));
        if let Some(at) = found {
            return Ok(Some(position + at as u64));
        }
        window_end = position;
    }
    Ok(None)
}

/// Reads the bytes for `starts` match positions at `position`: `starts` plus the needle's
/// length minus one, so a match that begins in the window but ends after it is complete.
fn read_window(
    snapshot: &HexSnapshot,
    query: &SearchQuery,
    position: u64,
    starts: u64,
) -> Result<Vec<u8>, HexError> {
    let len = (starts + query.needle.len() as u64 - 1).min(snapshot.len() - position);
    let mut buf = vec![0; usize::try_from(len).unwrap_or(0)];
    snapshot.read(position, &mut buf)?;
    Ok(buf)
}
