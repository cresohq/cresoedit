//! Line-based three-way merge used to undo one agent's edits while keeping everyone else's.

use std::ops::Range;
use std::time::{Duration, Instant};

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

/// Upper bound for a single line diff. Slower diffs fall back to a coarser (still valid) result.
const DIFF_DEADLINE: Duration = Duration::from_secs(2);

/// Both sides changed the same lines differently, so the merge needs a human decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MergeConflict;

/// A changed region: `base` lines replaced by `new` lines of the other text.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Hunk {
    base: Range<usize>,
    new: Range<usize>,
}

impl Hunk {
    const fn is_insert(&self) -> bool {
        self.base.start == self.base.end
    }

    /// Whether applying both hunks would be ambiguous. Neighbouring edits are allowed, except
    /// pure insertions at the boundary, whose relative order is unknown.
    const fn collides_with(&self, other: &Self) -> bool {
        let overlaps = self.base.start < other.base.end && other.base.start < self.base.end;
        overlaps
            || self.base.start == other.base.start
            || (self.is_insert() && self.base.start == other.base.end)
            || (other.is_insert() && other.base.start == self.base.end)
    }
}

/// Merges the changes `base → ours` and `base → theirs` line by line.
///
/// Identical changes on both sides are applied once. Returns [`MergeConflict`] when both sides
/// touch the same lines differently.
///
/// # Errors
///
/// Returns [`MergeConflict`] on overlapping, different edits.
pub(crate) fn merge3(base: &str, ours: &str, theirs: &str) -> Result<String, MergeConflict> {
    if ours == theirs || base == theirs {
        return Ok(ours.to_owned());
    }
    if base == ours {
        return Ok(theirs.to_owned());
    }
    let base_lines: Vec<&str> = base.split_inclusive('\n').collect();
    let our_lines: Vec<&str> = ours.split_inclusive('\n').collect();
    let their_lines: Vec<&str> = theirs.split_inclusive('\n').collect();
    let our_hunks = hunks(&base_lines, &our_lines);
    let their_hunks = hunks(&base_lines, &their_lines);

    let mut result = String::with_capacity(ours.len().max(theirs.len()));
    let mut position = 0usize;
    let mut next_ours = our_hunks.iter().peekable();
    let mut next_theirs = their_hunks.iter().peekable();
    loop {
        let first = match (next_ours.peek(), next_theirs.peek()) {
            (None, None) => break,
            (Some(a), Some(b)) => a.base.start.min(b.base.start),
            (Some(a), None) => a.base.start,
            (None, Some(b)) => b.base.start,
        };
        let mut group_ours = Vec::new();
        let mut group_theirs = Vec::new();
        // Seed the group with every hunk starting at the earliest position, then absorb hunks
        // that collide with anything already in the group.
        loop {
            let ours = next_ours.next_if(|hunk| {
                hunk.base.start == first || collides_any(hunk, &group_ours, &group_theirs)
            });
            let theirs = next_theirs.next_if(|hunk| {
                hunk.base.start == first || collides_any(hunk, &group_ours, &group_theirs)
            });
            if ours.is_none() && theirs.is_none() {
                break;
            }
            group_ours.extend(ours);
            group_theirs.extend(theirs);
        }
        let start = group_start(&group_ours, &group_theirs).ok_or(MergeConflict)?;
        let end = group_end(&group_ours, &group_theirs).ok_or(MergeConflict)?;
        push_lines(&mut result, &base_lines, position..start)?;
        let merged = match (group_ours.is_empty(), group_theirs.is_empty()) {
            (false, true) => apply(&base_lines, &our_lines, &group_ours, start..end)?,
            (true, false) => apply(&base_lines, &their_lines, &group_theirs, start..end)?,
            _ => {
                let a = apply(&base_lines, &our_lines, &group_ours, start..end)?;
                let b = apply(&base_lines, &their_lines, &group_theirs, start..end)?;
                if a != b {
                    return Err(MergeConflict);
                }
                a
            }
        };
        result.push_str(&merged);
        position = end;
    }
    push_lines(&mut result, &base_lines, position..base_lines.len())?;
    Ok(result)
}

fn collides_any(hunk: &Hunk, ours: &[&Hunk], theirs: &[&Hunk]) -> bool {
    ours.iter()
        .chain(theirs.iter())
        .any(|other| hunk.collides_with(other))
}

fn group_start(ours: &[&Hunk], theirs: &[&Hunk]) -> Option<usize> {
    ours.iter()
        .chain(theirs.iter())
        .map(|hunk| hunk.base.start)
        .min()
}

fn group_end(ours: &[&Hunk], theirs: &[&Hunk]) -> Option<usize> {
    ours.iter()
        .chain(theirs.iter())
        .map(|hunk| hunk.base.end)
        .max()
}

/// Applies one side's hunks to `base[range]`.
fn apply(
    base: &[&str],
    side: &[&str],
    hunks: &[&Hunk],
    range: Range<usize>,
) -> Result<String, MergeConflict> {
    let mut out = String::new();
    let mut cursor = range.start;
    for hunk in hunks {
        push_lines(&mut out, base, cursor..hunk.base.start)?;
        push_lines(&mut out, side, hunk.new.clone())?;
        cursor = hunk.base.end;
    }
    push_lines(&mut out, base, cursor..range.end)?;
    Ok(out)
}

fn push_lines(out: &mut String, lines: &[&str], range: Range<usize>) -> Result<(), MergeConflict> {
    if range.start >= range.end {
        return Ok(());
    }
    for line in lines.get(range).ok_or(MergeConflict)? {
        out.push_str(line);
    }
    Ok(())
}

/// Contiguous changed regions between `base` and `other`, ordered by base position.
fn hunks(base: &[&str], other: &[&str]) -> Vec<Hunk> {
    let deadline = Instant::now().checked_add(DIFF_DEADLINE);
    let ops = capture_diff_slices_deadline(Algorithm::Myers, base, other, deadline);
    let mut hunks: Vec<Hunk> = Vec::new();
    for op in ops {
        let (base_range, new_range) = match op {
            DiffOp::Equal { .. } => continue,
            DiffOp::Delete {
                old_index,
                old_len,
                new_index,
            } => (old_index..old_index + old_len, new_index..new_index),
            DiffOp::Insert {
                old_index,
                new_index,
                new_len,
            } => (old_index..old_index, new_index..new_index + new_len),
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => (
                old_index..old_index + old_len,
                new_index..new_index + new_len,
            ),
        };
        if let Some(last) = hunks.last_mut()
            && last.base.end == base_range.start
            && last.new.end == new_range.start
        {
            last.base.end = base_range.end;
            last.new.end = new_range.end;
        } else {
            hunks.push(Hunk {
                base: base_range,
                new: new_range,
            });
        }
    }
    hunks
}

/// Counts added and removed lines between two texts (for timeline summaries).
pub(crate) fn line_stats(old: &str, new: &str) -> (usize, usize) {
    if old == new {
        return (0, 0);
    }
    let old_lines: Vec<&str> = old.split_inclusive('\n').collect();
    let new_lines: Vec<&str> = new.split_inclusive('\n').collect();
    hunks(&old_lines, &new_lines)
        .iter()
        .fold((0, 0), |(added, removed), hunk| {
            (added + hunk.new.len(), removed + hunk.base.len())
        })
}

#[cfg(test)]
mod tests;
