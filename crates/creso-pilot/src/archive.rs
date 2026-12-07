//! Archiving finished results and restoring them.
//!
//! Archived results leave the results list (and the Remote Companion's Pilot view) and are kept
//! in a separate, capped list. Both lists are ordered by finish time, oldest first, like
//! `results.json`.

use std::collections::BTreeSet;

use crate::{IssueResult, ResultKind};

/// Archived results kept; the oldest drop out first.
pub const MAX_ARCHIVED: usize = 500;

/// A change to the results list and its archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchiveOp {
    /// Moves these results to the archive (one row, or every result shown).
    Archive(Vec<IssueResult>),
    /// Moves an archived result back to the results list.
    Restore(IssueResult),
}

/// Applies `op` to `results` and `archive`; `max_results` is the results list's own limit.
///
/// Results are matched by value. A restore into a full results list moves the list's oldest
/// entry to the archive instead of dropping it; a result older than every entry of a full list
/// cannot be restored ([`can_restore`]). Returns `true` when anything changed.
pub fn apply_archive_op(
    op: &ArchiveOp,
    results: &mut Vec<IssueResult>,
    archive: &mut Vec<IssueResult>,
    max_results: usize,
) -> bool {
    let changed = match op {
        ArchiveOp::Archive(items) => {
            let mut moved = false;
            for item in items {
                moved |= move_entry(item, results, archive);
            }
            moved
        }
        ArchiveOp::Restore(item) => {
            if !can_restore(item, results, max_results) {
                return false;
            }
            let restored = move_entry(item, archive, results);
            let excess = results.len().saturating_sub(max_results);
            for old in results.drain(..excess) {
                insert_by_finish(archive, old);
            }
            restored
        }
    };
    let excess = archive.len().saturating_sub(MAX_ARCHIVED);
    archive.drain(..excess);
    changed
}

/// `true` when `item` would stay in the results list after a restore: the list has room, or
/// `item` finished no earlier than the list's oldest entry (which then moves to the archive).
pub fn can_restore(item: &IssueResult, results: &[IssueResult], max_results: usize) -> bool {
    results.len() < max_results
        || results
            .first()
            .is_some_and(|oldest| oldest.finished_at <= item.finished_at)
}

/// Results that still need the user: the newest result of an issue that failed (Retry is
/// offered), is blocked with a question, or has an open pull request.
pub fn waiting_on_user(results: &[IssueResult]) -> Vec<&IssueResult> {
    let mut seen = BTreeSet::new();
    results
        .iter()
        .rev()
        .filter(|result| seen.insert(result.issue))
        .filter(|result| {
            matches!(
                result.kind,
                ResultKind::Failed | ResultKind::Blocked | ResultKind::PrOpen
            )
        })
        .collect()
}

/// Moves the newest entry equal to `item` from `from` to `to`.
fn move_entry(item: &IssueResult, from: &mut Vec<IssueResult>, to: &mut Vec<IssueResult>) -> bool {
    let Some(index) = from.iter().rposition(|entry| entry == item) else {
        return false;
    };
    let entry = from.remove(index);
    insert_by_finish(to, entry);
    true
}

/// Inserts after every entry that finished at the same time or earlier.
fn insert_by_finish(list: &mut Vec<IssueResult>, entry: IssueResult) {
    let index = list.partition_point(|other| other.finished_at <= entry.finished_at);
    list.insert(index, entry);
}

#[cfg(test)]
mod tests;
