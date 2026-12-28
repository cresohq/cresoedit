//! Per-line color runs of the minimap picture and their incremental update after edits.
//!
//! A line is a list of [`Run`]s: column spans of non-whitespace text in one syntax color. Lines
//! are shared (`Arc`) so splicing an edit into a long file copies pointers, not runs.

use std::ops::Range;
use std::sync::Arc;

use creso_core::Rope;
use creso_kit::component::input::RopeExt as _;

/// Columns past this one are not drawn. Wider minimaps than this would only show empty space.
pub(crate) const MAX_COLUMNS: u16 = 240;

/// Straight (non-premultiplied) RGBA color.
pub(crate) type Rgba8 = [u8; 4];

/// Non-whitespace text from column `start` up to (excluding) `end` in one color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) start: u16,
    pub(crate) end: u16,
    pub(crate) color: Rgba8,
}

/// The runs of one line, left to right.
pub(crate) type LineRuns = Arc<[Run]>;

/// A style run of the highlighter: an absolute byte range and its color (`None` = default text).
pub(crate) type StyleRun = (Range<usize>, Option<Rgba8>);

/// Builds the runs of every line in `chunk`, a whole-line slice of the text starting at byte
/// `chunk_start`. `styles` are sorted absolute byte ranges; bytes they do not cover use
/// `default`. Returns exactly `line_count` lines.
pub(crate) fn chunk_runs(
    chunk: &str,
    chunk_start: usize,
    line_count: usize,
    styles: &[StyleRun],
    default: Rgba8,
    tab_size: u16,
) -> Vec<LineRuns> {
    let mut lines = Vec::with_capacity(line_count);
    let mut style_index = 0;
    let mut offset = chunk_start;
    for line in chunk.split('\n').take(line_count) {
        let text = line.strip_suffix('\r').unwrap_or(line);
        lines.push(line_runs(
            text,
            offset,
            styles,
            &mut style_index,
            default,
            tab_size,
        ));
        offset += line.len() + 1;
    }
    lines.resize_with(line_count, || Arc::from([]));
    lines
}

/// Runs of one line starting at absolute byte `line_start`. `style_index` is the first style
/// that may still overlap this line and is advanced for the next line.
fn line_runs(
    line: &str,
    line_start: usize,
    styles: &[StyleRun],
    style_index: &mut usize,
    default: Rgba8,
    tab_size: u16,
) -> LineRuns {
    let mut runs: Vec<Run> = Vec::new();
    let mut column: u16 = 0;
    let tab = tab_size.max(1);
    for (byte, ch) in line.char_indices() {
        if column >= MAX_COLUMNS {
            break;
        }
        let next_column = if ch == '\t' {
            (column / tab + 1).saturating_mul(tab)
        } else {
            column.saturating_add(1)
        }
        .min(MAX_COLUMNS);
        if !ch.is_whitespace() {
            let color = color_at(line_start + byte, styles, style_index).unwrap_or(default);
            match runs.last_mut() {
                Some(run) if run.end == column && run.color == color => run.end = next_column,
                _ => runs.push(Run {
                    start: column,
                    end: next_column,
                    color,
                }),
            }
        }
        column = next_column;
    }
    // Skip the styles that end inside this line; the next line starts after its `\n`.
    let line_end = line_start + line.len();
    while styles
        .get(*style_index)
        .is_some_and(|(range, _)| range.end <= line_end)
    {
        *style_index += 1;
    }
    runs.into()
}

/// Color of the style covering `offset`, moving `index` forward past styles that end before it.
fn color_at(offset: usize, styles: &[StyleRun], index: &mut usize) -> Option<Rgba8> {
    while let Some((range, color)) = styles.get(*index) {
        if range.end <= offset {
            *index += 1;
            continue;
        }
        return if range.start <= offset { *color } else { None };
    }
    None
}

/// Lines `start..old_end` of the old text were replaced by lines `start..new_end` of the new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineSplice {
    pub(crate) start: usize,
    pub(crate) old_end: usize,
    pub(crate) new_end: usize,
}

impl LineSplice {
    /// The whole new text replaces everything.
    pub(crate) const fn full(old_lines: usize, new_lines: usize) -> Self {
        Self {
            start: 0,
            old_end: old_lines,
            new_end: new_lines,
        }
    }
}

/// The smallest line range that differs between `old` and `new` (common leading and trailing
/// lines are kept), or `None` when the texts have the same lines.
///
/// Compares line by line, so it costs up to one pass over the text: run it off the UI thread.
pub(crate) fn changed_lines(old: &Rope, new: &Rope) -> Option<LineSplice> {
    let old_lines = old.lines_len();
    let new_lines = new.lines_len();
    let shorter = old_lines.min(new_lines);
    let prefix = (0..shorter)
        .find(|&row| old.slice_line(row) != new.slice_line(row))
        .unwrap_or(shorter);
    if prefix == old_lines && prefix == new_lines {
        return None;
    }
    let suffix = (0..shorter - prefix)
        .find(|&back| old.slice_line(old_lines - 1 - back) != new.slice_line(new_lines - 1 - back))
        .unwrap_or(shorter - prefix);
    Some(LineSplice {
        start: prefix,
        old_end: old_lines - suffix,
        new_end: new_lines - suffix,
    })
}

/// Replaces the lines of `splice` in `lines` with `replacement` (the runs of
/// `splice.start..splice.new_end`).
pub(crate) fn splice_lines(
    lines: &mut Vec<LineRuns>,
    splice: LineSplice,
    replacement: Vec<LineRuns>,
) {
    let end = splice.old_end.min(lines.len());
    let start = splice.start.min(end);
    lines.splice(start..end, replacement);
}

/// Consecutive unchanged lines after an edit that end the restyle. Syntax colors can change on
/// lines whose text did not (opening a block comment recolors what follows), so restyling goes
/// on past the edit until the new colors match the old ones again.
pub(crate) const SETTLE_LINES: usize = 3;

/// How many of the freshly styled `new` lines differ from the `old` lines they replace before
/// [`SETTLE_LINES`] lines in a row match again. `None` when they do not settle within `new`,
/// unless `at_end` says the file ends here (then trailing matches still count).
pub(crate) fn settled_len(old: &[LineRuns], new: &[LineRuns], at_end: bool) -> Option<usize> {
    let mut matching = 0;
    for (index, line) in new.iter().enumerate() {
        // Blank rows carry no evidence that the syntax state has converged.
        if !line.is_empty() && old.get(index) == Some(line) {
            matching += 1;
            if matching == SETTLE_LINES {
                return Some(index + 1 - SETTLE_LINES);
            }
        } else {
            matching = 0;
        }
    }
    at_end.then(|| new.len() - matching)
}

#[cfg(test)]
mod tests;
