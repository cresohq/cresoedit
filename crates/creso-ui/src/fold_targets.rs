//! Which fold range the Fold / Unfold commands act on, from the editor's fold candidates.
//!
//! A [`FoldRange`] keeps its first line and its last line visible and hides the lines between
//! them, so a range "contains" a line from its start up to (not including) its end line: the
//! closing `}` of a block belongs to the block around it, as in VS Code.

use creso_kit::base::input::FoldRange;

/// `true` when `line` is inside `range` for the fold commands.
const fn contains(range: &FoldRange, line: usize) -> bool {
    range.start_line <= line && line < range.end_line
}

/// `true` when folding `range` hides `line`.
const fn hides(range: &FoldRange, line: usize) -> bool {
    range.start_line < line && line < range.end_line
}

fn is_folded(folded: &[FoldRange], start_line: usize) -> bool {
    folded.iter().any(|range| range.start_line == start_line)
}

/// Start line of the range Fold folds for a cursor on `line`: the innermost open candidate that
/// contains the line, so folding again folds the range around it.
pub(crate) fn fold_target(
    candidates: &[FoldRange],
    folded: &[FoldRange],
    line: usize,
) -> Option<usize> {
    candidates
        .iter()
        .filter(|range| contains(range, line) && !is_folded(folded, range.start_line))
        .map(|range| range.start_line)
        .max()
}

/// Start line of the range Unfold opens for a cursor on `line`: the innermost folded range that
/// contains the line (the cursor rests on the first line of a fold).
pub(crate) fn unfold_target(folded: &[FoldRange], line: usize) -> Option<usize> {
    folded
        .iter()
        .filter(|range| contains(range, line))
        .map(|range| range.start_line)
        .max()
}

/// First line of the outermost fold that hides `line`, where a hidden cursor should move to.
pub(crate) fn visible_line(folded: &[FoldRange], line: usize) -> Option<usize> {
    folded
        .iter()
        .filter(|range| hides(range, line))
        .map(|range| range.start_line)
        .min()
}

/// Start lines of the folds that hide one of the lines `first..=last`. A fold keeps its own first
/// and last line visible.
pub(crate) fn folds_hiding(folded: &[FoldRange], first: usize, last: usize) -> Vec<usize> {
    folded
        .iter()
        .filter(|range| range.start_line < last && first < range.end_line)
        .filter(|range| range.start_line + 1 < range.end_line)
        .map(|range| range.start_line)
        .collect()
}

#[cfg(test)]
mod tests;
