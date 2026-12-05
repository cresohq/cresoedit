//! Sticky scroll: which enclosing scopes stay pinned at the top of the editor.
//!
//! The editor pins the first line of every scope (function, class, block) that encloses the line
//! at the top of the viewport, outermost first. Pins take up rows at the top, so pin `k` belongs to
//! the scope around the line that would be visible in row `k`. When a scope ends, its pin is
//! pushed up by the line after it instead of disappearing at once.
//!
//! The work is split in two so scrolling stays cheap:
//! - [`pinned_scopes`] picks the scopes. Its result only changes when the top visible row or the
//!   buffer changes, so [`StickyScrollCache`] keeps it between frames.
//! - [`pin_tops`] places the pins for the current sub-row scroll position (the push-up). It only
//!   does a few float operations per pin.

/// Fewest pinned lines the setting allows.
pub const MIN_STICKY_SCROLL_LINES: usize = 1;
/// Most pinned lines the setting allows.
pub const MAX_STICKY_SCROLL_LINES: usize = 10;
/// Default number of pinned lines.
pub const DEFAULT_STICKY_SCROLL_LINES: usize = 5;

/// A scope chosen to be pinned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinnedScope {
    /// Buffer line of the scope's first line, which is what the pin shows.
    pub line: usize,
    /// Buffer line of the scope's last line.
    pub end_line: usize,
    /// Row (counted from the top of the viewport) where the first line after the scope starts,
    /// when that row is among the rows given to [`pinned_scopes`]. The pin may not reach below
    /// the top of this row, which is what pushes it up.
    pub release_row: Option<usize>,
}

/// Picks the scopes to pin, outermost first.
///
/// - `scopes`: the candidate scopes, **sorted by start line** (as the editor's fold candidates
///   are). `lines_of` returns the `(start_line, end_line)` of one of them; scopes on a single
///   line are ignored.
/// - `rows`: the buffer line shown in each display row, starting with the row at the top of the
///   viewport. Folded lines are absent and soft-wrapped lines repeat, so this works for every
///   layout. Give it at least `max_lines + 2` rows (fewer near the end of the document) so pushing
///   up can be detected.
/// - `max_lines`: the most pins to return.
///
/// Pin `k` is the outermost scope that is nested in pin `k - 1`, starts above row `k` and still
/// contains the line in row `k`.
pub fn pinned_scopes<S>(
    scopes: &[S],
    lines_of: impl Fn(&S) -> (usize, usize),
    rows: &[usize],
    max_lines: usize,
) -> Vec<PinnedScope> {
    let mut pins: Vec<PinnedScope> = Vec::new();
    while pins.len() < max_lines {
        let slot = pins.len();
        let Some(&line_under) = rows.get(slot) else {
            break;
        };
        let (after_start, within_end) = pins
            .last()
            .map_or((None, usize::MAX), |pin| (Some(pin.line), pin.end_line));
        // Candidates start after the previous pin and above the line under this slot.
        let first = after_start.map_or(0, |start| {
            scopes.partition_point(|s| lines_of(s).0 <= start)
        });
        let last = scopes.partition_point(|s| lines_of(s).0 < line_under);
        let found = scopes
            .get(first..last)
            .unwrap_or_default()
            .iter()
            .map(&lines_of)
            .find(|&(start, end)| end > start && end >= line_under && end <= within_end);
        let Some((line, end_line)) = found else {
            break;
        };
        let release_row = rows
            .iter()
            .enumerate()
            .skip(slot + 1)
            .find(|&(_, &row_line)| row_line > end_line)
            .map(|(row, _)| row);
        pins.push(PinnedScope {
            line,
            end_line,
            release_row,
        });
    }
    pins
}

/// The top of each pin in rows from the top of the viewport, for a viewport whose top row is
/// scrolled `scroll_fraction` (`0.0..1.0`) of a row out of view.
///
/// A pin normally sits in its slot (`k`). Once the line after its scope scrolls into the slot
/// below, the pin rides on top of that line, so it slides up smoothly instead of jumping.
pub fn pin_tops(
    pins: &[PinnedScope],
    scroll_fraction: f32,
) -> impl Iterator<Item = (usize, f32)> + '_ {
    let fraction = if scroll_fraction.is_finite() {
        scroll_fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    pins.iter().enumerate().map(move |(slot, pin)| {
        let resting = row_count(slot);
        let top = pin
            .release_row
            .map_or(resting, |row| resting.min(row_count(row) - 1.0 - fraction));
        (pin.line, top)
    })
}

/// A row count as `f32`. Pins and their rows are few, so saturating is never reached in practice.
fn row_count(rows: usize) -> f32 {
    u16::try_from(rows).map_or_else(|_| f32::from(u16::MAX), f32::from)
}

/// Keeps the result of [`pinned_scopes`] between frames.
///
/// `K` identifies everything the pins depend on besides the viewport fraction: the top display
/// row and whatever changes when the buffer, folds, or scopes change.
#[derive(Debug, Clone)]
pub struct StickyScrollCache<K> {
    key: Option<K>,
    pins: Vec<PinnedScope>,
}

impl<K> Default for StickyScrollCache<K> {
    fn default() -> Self {
        Self {
            key: None,
            pins: Vec::new(),
        }
    }
}

impl<K: PartialEq> StickyScrollCache<K> {
    /// The pins for `key`, computed with `compute` only when `key` differs from the last call.
    pub fn pins(&mut self, key: K, compute: impl FnOnce() -> Vec<PinnedScope>) -> &[PinnedScope] {
        if self.key.as_ref() != Some(&key) {
            self.pins = compute();
            self.key = Some(key);
        }
        &self.pins
    }
}

#[cfg(test)]
mod tests;
