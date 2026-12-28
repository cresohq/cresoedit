//! Where the conflicts of a file stand in the editor, in buffer rows: the tinted lines, the blank
//! rows for the buttons above each block, and those for a proposal below it.

use std::ops::Range;

use creso_core::Rope;
use creso_core::merge_conflict::ConflictBlock;
use creso_kit::component::ActiveTheme as _;
use creso_kit::component::Theme;
use creso_kit::component::input::{LineDecoration, LineDecorationProvider, RopeExt as _};
use creso_kit::{App, Hsla};

use super::Metrics;

/// Height of a row of buttons in logical pixels, before UI scaling.
const BAR_PX: f32 = 20.0;
/// Extra height while the bar shows a note.
const NOTE_PX: f32 = 18.0;

/// Why a line is tinted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tint {
    /// The `<<<<<<<` line.
    CurrentMarker,
    Current,
    /// The merge base, with its `|||||||` line.
    Base,
    Incoming,
    /// The `>>>>>>>` line.
    IncomingMarker,
    /// The whole block while a proposal for it is shown.
    Replaced,
}

impl Tint {
    pub(super) fn color(self, theme: &Theme) -> Hsla {
        match self {
            Self::CurrentMarker => theme.success.opacity(0.36),
            Self::Current => theme.success.opacity(0.22),
            Self::Base => theme.muted_foreground.opacity(0.14),
            Self::Incoming => incoming_color(theme).opacity(0.22),
            Self::IncomingMarker => incoming_color(theme).opacity(0.36),
            Self::Replaced => theme.danger.opacity(0.18),
        }
    }
}

/// A blue close to the theme's `info` color. That color itself is a teal in some themes, which is
/// hard to tell from the green of the current side, and an orange in others.
fn incoming_color(theme: &Theme) -> Hsla {
    Hsla {
        h: 212.0 / 360.0,
        s: theme.info.s.max(0.6),
        l: theme.info.l.max(0.42),
        a: 1.0,
    }
}

/// The rows of one block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BlockRows {
    /// Row of the `<<<<<<<` line.
    pub(super) first: usize,
    /// Row of the `>>>>>>>` line.
    pub(super) last: usize,
    /// Row of the `|||||||` line, if there is one.
    base: Option<usize>,
    separator: usize,
}

impl BlockRows {
    pub(super) fn new(text: &Rope, block: &ConflictBlock) -> Self {
        let row = |offset: usize| text.offset_to_point(offset.min(text.len())).row;
        let first = row(block.range.start);
        let end = text.offset_to_point(block.range.end.min(text.len()));
        // The range ends behind the line break of its last line, if that has one.
        let last = if end.column == 0 {
            end.row.saturating_sub(1)
        } else {
            end.row
        };
        Self {
            first,
            last: last.max(first),
            base: block
                .base
                .as_ref()
                .map(|base| row(base.start).saturating_sub(1)),
            separator: row(block.incoming.start).saturating_sub(1),
        }
    }

    fn tints(&self) -> Vec<(Range<usize>, Tint)> {
        let current_end = self.base.unwrap_or(self.separator);
        let mut tints = vec![
            (self.first..self.first + 1, Tint::CurrentMarker),
            (self.first + 1..current_end, Tint::Current),
        ];
        if let Some(base) = self.base {
            tints.push((base..self.separator, Tint::Base));
        }
        tints.push((self.separator + 1..self.last, Tint::Incoming));
        tints.push((self.last..self.last + 1, Tint::IncomingMarker));
        tints
    }
}

/// The tinted lines of a file, in row order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct TintedRows(Vec<(Range<usize>, Tint)>);

impl TintedRows {
    /// Adds the lines of one block; `replaced` when a proposal for it is shown.
    pub(super) fn push(&mut self, rows: &BlockRows, replaced: bool) {
        if replaced {
            self.0.push((rows.first..rows.last + 1, Tint::Replaced));
        } else {
            self.0.extend(
                rows.tints()
                    .into_iter()
                    .filter(|(rows, _)| !rows.is_empty()),
            );
        }
    }

    /// The tints of the lines in `visible`.
    fn within(&self, visible: &Range<usize>) -> impl Iterator<Item = (usize, Tint)> {
        let first = self
            .0
            .partition_point(|(rows, _)| rows.end <= visible.start);
        let visible = visible.clone();
        self.0
            .iter()
            .skip(first)
            .take_while({
                let end = visible.end;
                move |(rows, _)| rows.start < end
            })
            .flat_map(move |(rows, tint)| {
                (rows.start.max(visible.start)..rows.end.min(visible.end))
                    .map(move |row| (row, *tint))
            })
    }
}

impl LineDecorationProvider for TintedRows {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let theme = cx.theme();
        self.within(&rows)
            .map(|(row, tint)| LineDecoration::new(row).with_background(tint.color(theme)))
            .collect()
    }
}

/// Rows of editor line height the bar above a block needs.
pub(super) fn bar_rows(metrics: Metrics, has_note: bool) -> usize {
    let height = (BAR_PX + if has_note { NOTE_PX } else { 0.0 }) * metrics.ui_scale.max(0.5);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a small positive row count"
    )]
    let rows = (height / metrics.line_height.max(1.0)).ceil() as usize;
    rows.max(1)
}

#[cfg(test)]
mod tests;
