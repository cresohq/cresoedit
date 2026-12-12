//! Go Back / Go Forward through cursor jumps, like a browser's history.
//!
//! The UI records where the caret was *before* a jump (Go to Definition, Quick Open, a search
//! result, …). [`NavHistory::back`] returns to the latest such place and remembers where the
//! caret was, so [`NavHistory::forward`] can undo it. Recording after going back drops the
//! forward entries.

use std::collections::VecDeque;
use std::path::PathBuf;

/// How many places each direction keeps. The oldest one is dropped beyond this.
pub const NAV_HISTORY_CAPACITY: usize = 100;

/// Places in the same file at most this many lines apart are one entry.
pub const NAV_MERGE_LINES: u32 = 5;

/// A caret move inside one file (a click, Find) of at least this many lines counts as a jump.
pub const NAV_FAR_JUMP_LINES: u32 = 10;

/// A caret position in a file. Lines and columns are 0-based, as the editor reports them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavLocation {
    /// The file.
    pub path: PathBuf,
    /// 0-based line.
    pub line: u32,
    /// 0-based column in the editor's units.
    pub column: u32,
}

impl NavLocation {
    /// A location in `path` at the 0-based `line` and `column`.
    pub fn new(path: impl Into<PathBuf>, line: u32, column: u32) -> Self {
        Self {
            path: path.into(),
            line,
            column,
        }
    }

    /// Whether `other` is in the same file within [`NAV_MERGE_LINES`] lines.
    fn is_near(&self, other: &Self) -> bool {
        self.path == other.path && self.line.abs_diff(other.line) <= NAV_MERGE_LINES
    }

    /// Whether `other` is on the same line of the same file.
    fn is_same_line(&self, other: &Self) -> bool {
        self.path == other.path && self.line == other.line
    }
}

/// Whether moving the caret from line `from` to line `to` in one file is far enough to record.
pub const fn is_far_jump(from: u32, to: u32) -> bool {
    from.abs_diff(to) >= NAV_FAR_JUMP_LINES
}

/// The navigation history of one window.
#[derive(Debug, Clone, Default)]
pub struct NavHistory {
    /// Places to go back to, oldest first.
    back: VecDeque<NavLocation>,
    /// Places to go forward to, the next one last.
    forward: Vec<NavLocation>,
}

impl NavHistory {
    /// An empty history.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records `origin`, where the caret was before a jump. Drops the forward entries. An
    /// origin near the latest entry replaces it instead of adding one.
    pub fn record(&mut self, origin: NavLocation) {
        self.forward.clear();
        self.push_back(origin);
    }

    /// The place to go back to from `current`, the caret now (`None` without an editor).
    /// `current` becomes the next forward entry. Entries on the line of `current` are skipped,
    /// since going there would not move. `None` when there is nothing to go back to.
    pub fn back(&mut self, current: Option<NavLocation>) -> Option<NavLocation> {
        let target = pop_skipping(current.as_ref(), || self.back.pop_back())?;
        if let Some(current) = current {
            self.forward.push(current);
            if self.forward.len() > NAV_HISTORY_CAPACITY {
                self.forward.remove(0);
            }
        }
        Some(target)
    }

    /// The place to go forward to from `current`, undoing a [`Self::back`]. `current` becomes
    /// the latest back entry (merged like [`Self::record`]). `None` when there is nothing to go
    /// forward to.
    pub fn forward(&mut self, current: Option<NavLocation>) -> Option<NavLocation> {
        let target = pop_skipping(current.as_ref(), || self.forward.pop())?;
        if let Some(current) = current {
            self.push_back(current);
        }
        Some(target)
    }

    /// Adds `location` as the latest back entry, or replaces the latest one when it is near.
    fn push_back(&mut self, location: NavLocation) {
        if let Some(last) = self.back.back_mut()
            && last.is_near(&location)
        {
            *last = location;
            return;
        }
        self.back.push_back(location);
        if self.back.len() > NAV_HISTORY_CAPACITY {
            self.back.pop_front();
        }
    }

    /// The back entries, oldest first.
    #[cfg(test)]
    pub(crate) fn back_entries(&self) -> impl Iterator<Item = &NavLocation> {
        self.back.iter()
    }

    /// The forward entries, the next one first.
    #[cfg(test)]
    pub(crate) fn forward_entries(&self) -> impl Iterator<Item = &NavLocation> {
        self.forward.iter().rev()
    }
}

/// Pops entries until one is not on the line of `current`.
fn pop_skipping(
    current: Option<&NavLocation>,
    mut pop: impl FnMut() -> Option<NavLocation>,
) -> Option<NavLocation> {
    loop {
        let entry = pop()?;
        if !current.is_some_and(|current| current.is_same_line(&entry)) {
            return Some(entry);
        }
    }
}

#[cfg(test)]
mod tests;
