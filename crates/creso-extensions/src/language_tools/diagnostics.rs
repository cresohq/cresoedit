//! The problems of one open document: accepted per revision, moved along with edits.

use std::collections::VecDeque;
use std::ops::Range;

use creso_core::Rope;
use creso_extension_api::language::{Diagnostic, Report};

/// Edits remembered to move a late report along with them.
const MAX_MOVES: usize = 512;

/// One edit after `revision`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Move {
    revision: u64,
    range: Range<usize>,
    new_len: usize,
}

/// Problems of one document and the revisions they belong to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentDiagnostics {
    /// The document's current revision.
    revision: u64,
    /// Revision of the accepted report, when no edit happened since.
    reported: Option<u64>,
    /// Counts accepted reports, so a fix offered from one report never applies from another.
    serial: u64,
    items: Vec<Diagnostic>,
    /// Revision the newest accepted report was made for.
    newest: u64,
    /// The latest edits, oldest first. Complete for reports since `complete_from`.
    moves: VecDeque<Move>,
    complete_from: u64,
}

impl DocumentDiagnostics {
    /// No problems yet, for a document at `revision`.
    pub const fn new(revision: u64) -> Self {
        Self {
            revision,
            reported: None,
            serial: 0,
            items: Vec::new(),
            newest: revision,
            moves: VecDeque::new(),
            complete_from: revision,
        }
    }

    /// The document's current revision.
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Identifies the accepted report the current problems come from.
    pub const fn serial(&self) -> u64 {
        self.serial
    }

    /// The problems, in the order the extension reported them.
    pub fn items(&self) -> &[Diagnostic] {
        &self.items
    }

    /// Whether the text is still at the revision of the shown problems, so their fixes apply.
    pub fn fixes_apply(&self) -> bool {
        self.reported == Some(self.revision)
    }

    /// Takes a report for `revision`. Returns whether it replaced the problems: reports for an
    /// older revision are dropped, and so are reports that keep the current problems.
    pub fn accept(&mut self, revision: u64, report: Report) -> bool {
        if revision != self.revision {
            return false;
        }
        let Some(items) = report.diagnostics else {
            return false;
        };
        self.reported = Some(revision);
        self.newest = revision;
        self.serial = self.serial.wrapping_add(1);
        self.items = items;
        true
    }

    /// Like [`Self::accept`], but also takes a report for a slightly older revision and moves
    /// its problems along with the edits since. For reports the extension publishes on its own:
    /// it may not send them again when the later edits did not change its problems.
    pub fn accept_late(&mut self, revision: u64, report: Report) -> bool {
        if revision == self.revision {
            return self.accept(revision, report);
        }
        let known =
            revision < self.revision && revision >= self.complete_from && revision >= self.newest;
        let Some(mut items) = report.diagnostics.filter(|_| known) else {
            return false;
        };
        for edit in self.moves.iter().filter(|edit| edit.revision >= revision) {
            shift(&mut items, &edit.range, edit.new_len);
        }
        self.reported = None;
        self.newest = revision;
        self.serial = self.serial.wrapping_add(1);
        self.items = items;
        true
    }

    /// Moves the problems for one edit: `range` of the previous text became `new_len` bytes.
    /// A problem whose whole text was deleted disappears. Call [`Self::advance`] after the edits
    /// of one change.
    pub fn edit(&mut self, range: &Range<usize>, new_len: usize) {
        self.reported = None;
        shift(&mut self.items, range, new_len);
        if self.moves.len() == MAX_MOVES
            && let Some(dropped) = self.moves.pop_front()
        {
            self.complete_from = dropped.revision.saturating_add(1);
        }
        self.moves.push_back(Move {
            revision: self.revision,
            range: range.clone(),
            new_len,
        });
    }

    /// Records the document's revision after a change.
    pub const fn advance(&mut self, revision: u64) {
        if revision != self.revision {
            self.reported = None;
            self.revision = revision;
        }
    }

    /// Problems on the character at `offset`, including empty ones that start there.
    pub fn at(&self, offset: usize) -> impl Iterator<Item = (usize, &Diagnostic)> {
        self.items.iter().enumerate().filter(move |(_, item)| {
            let range = &item.range;
            range.contains(&offset) || (range.is_empty() && offset == range.start)
        })
    }

    /// Problems that intersect `range`, for drawing the visible lines.
    pub fn within(&self, range: Range<usize>) -> impl Iterator<Item = &Diagnostic> {
        self.items.iter().filter(move |item| {
            item.range.start < range.end && (item.range.end > range.start || item.range.is_empty())
        })
    }

    /// The edits of fix `fix` of problem `index` from the report with `serial`, checked against
    /// the current text.
    ///
    /// # Errors
    /// A user-facing reason when the text or the problems changed since the fix was offered, or
    /// the fix does not fit the text.
    pub fn fix_edits(
        &self,
        serial: u64,
        index: usize,
        fix: usize,
        text: &Rope,
    ) -> Result<Vec<(Range<usize>, String)>, &'static str> {
        if !self.fixes_apply() {
            return Err("The text changed after the extension suggested this fix.");
        }
        if serial != self.serial {
            return Err("The problems changed after this fix was offered. Try again.");
        }
        let fix = self
            .items
            .get(index)
            .and_then(|item| item.fixes.get(fix))
            .ok_or("The fix is no longer available.")?;
        let fits = fix.validate(text.len()).is_ok()
            && fix.edits.iter().all(|edit| {
                text.is_char_boundary(edit.range.start) && text.is_char_boundary(edit.range.end)
            });
        if !fits {
            return Err("The extension returned an invalid fix.");
        }
        Ok(fix
            .edits
            .iter()
            .map(|edit| (edit.range.clone(), edit.text.clone()))
            .collect())
    }
}

fn shift(items: &mut Vec<Diagnostic>, range: &Range<usize>, new_len: usize) {
    items.retain_mut(|item| {
        let was_empty = item.range.is_empty();
        let start = shift_start(item.range.start, range, new_len);
        let end = shift_end(item.range.end, range, new_len).max(start);
        item.range = start..end;
        was_empty || !item.range.is_empty()
    });
}

/// Checks a report against the text of its revision: limits, order of the colors and character
/// boundaries.
///
/// # Errors
/// Names the broken rule.
pub fn check_report(report: &Report, text: &Rope) -> Result<(), &'static str> {
    report.validate(text.len())?;
    let boundaries = |range: &Range<usize>| {
        text.is_char_boundary(range.start) && text.is_char_boundary(range.end)
    };
    let fits = report.diagnostics.iter().flatten().all(|item| {
        boundaries(&item.range)
            && item
                .fixes
                .iter()
                .flat_map(|fix| &fix.edits)
                .all(|edit| boundaries(&edit.range))
    });
    if !fits {
        return Err("problem range splits a character");
    }
    if let Some(sets) = report.decorations.as_deref() {
        super::decorations::check_decorations(sets, text)?;
    }
    report
        .colors
        .as_deref()
        .map_or(Ok(()), |colors| super::colors::check_colors(colors, text))
}

const fn shift_start(offset: usize, edit: &Range<usize>, new_len: usize) -> usize {
    if offset < edit.start {
        offset
    } else if offset >= edit.end {
        offset - (edit.end - edit.start) + new_len
    } else {
        edit.start
    }
}

const fn shift_end(offset: usize, edit: &Range<usize>, new_len: usize) -> usize {
    if offset <= edit.start {
        offset
    } else if offset >= edit.end {
        offset - (edit.end - edit.start) + new_len
    } else {
        edit.start + new_len
    }
}

#[cfg(test)]
mod tests;
