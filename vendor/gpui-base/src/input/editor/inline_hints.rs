//! CresoEdit patch: inline hints, display-only text between the bytes of a code editor's rows.

use std::{ops::Range, rc::Rc};

use gpui::{
    App, Bounds, Context, Font, Hsla, Pixels, Point, SharedString, TextRun, Window, point, size,
};
use ropey::Rope;

use super::display_map::PlacedHint;
use super::{EditorMode, InputBaseState, RopeExt as _};

/// Which text an [`InlineHint`] belongs to, and so where a caret at its offset stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineHintSide {
    /// The hint follows the text before its offset, like a type hint after a name. A caret at
    /// the offset stands left of the hint, directly after the preceding text.
    After,
    /// The hint precedes the text at its offset, like a parameter name before an argument. A
    /// caret at the offset stands right of the hint, directly before the following text.
    Before,
}

/// Short display-only text the application places at a byte offset of the buffer.
///
/// A hint takes part in the layout of its row: the text after it on the row moves right by
/// its width. It is not part of the buffer, so carets, selections, copying, search, IME, and
/// undo work on the buffer text alone, and a click on a hint places the caret at its offset.
///
/// Hints at the same offset are drawn in the provider's order, those with
/// [`InlineHintSide::After`] first. With hints of both sides at one offset, a caret there
/// stands directly after the preceding text.
#[derive(Clone, Debug, PartialEq)]
pub struct InlineHint {
    offset: usize,
    text: SharedString,
    side: InlineHintSide,
    color: Hsla,
    background: Option<Hsla>,
    id: u64,
}

impl InlineHint {
    /// A hint of `text` in `color` at the UTF-8 byte `offset`, which must be a character
    /// boundary of the buffer. Hints at other offsets are not drawn.
    pub fn new(
        offset: usize,
        text: impl Into<SharedString>,
        side: InlineHintSide,
        color: Hsla,
    ) -> Self {
        Self {
            offset,
            text: text.into(),
            side,
            color,
            background: None,
            id: 0,
        }
    }

    /// Paint a rounded background of `color` behind the hint.
    pub fn with_background(mut self, color: Hsla) -> Self {
        self.background = Some(color);
        self
    }

    /// An application-defined id, returned by [`InputBaseState::inline_hint_at`].
    pub fn with_id(mut self, id: u64) -> Self {
        self.id = id;
        self
    }

    /// The UTF-8 byte offset in the buffer.
    pub fn offset(&self) -> usize {
        self.offset
    }

    /// The text drawn.
    pub fn text(&self) -> &SharedString {
        &self.text
    }

    /// Which text the hint belongs to.
    pub fn side(&self) -> InlineHintSide {
        self.side
    }

    /// The color of the text.
    pub fn color(&self) -> Hsla {
        self.color
    }

    /// The color of the background, if any.
    pub fn background(&self) -> Option<Hsla> {
        self.background
    }

    /// The application-defined id, `0` unless set.
    pub fn id(&self) -> u64 {
        self.id
    }
}

/// Supplies the inline hints of the lines a code editor lays out.
///
/// The editor asks during every layout, once per run of contiguous visible lines, so an
/// implementation must be cheap. Folded lines are never asked for. The editor does not watch
/// the provider: notify the editor when its hints change for reasons other than an edit.
///
/// Hints are drawn in code editors only, and not on rows that are not shaped: lines laid out
/// as inline tokens, the windowed rows of very long lines, and wrapped rows far from the
/// viewport. Soft wrap ignores hints: rows are wrapped by their text alone, so a hint can
/// reach past the wrap width. A hint is drawn on the wrapped row its offset is on (an offset
/// at a wrap boundary on the row that starts there, the end of a line on its last row).
pub trait InlineHintProvider {
    /// Return the hints whose offset lies in `range`, both ends included, sorted by offset.
    ///
    /// `range` covers whole buffer lines, from the start of the first to the end of the last
    /// (without its line break).
    fn inline_hints(&self, range: Range<usize>, cx: &App) -> Vec<InlineHint>;
}

/// An inline hint under a position, as last painted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InlineHintHit {
    /// The id set with [`InlineHint::with_id`].
    pub id: u64,
    /// The hint's box, padding included, in window coordinates.
    pub bounds: Bounds<Pixels>,
}

impl InputBaseState<EditorMode> {
    /// Set the provider of inline hints, or `None` to show none.
    ///
    /// The editor does not watch the provider. Notify the editor when what it
    /// would return changes for reasons other than an edit.
    pub fn set_inline_hint_provider(
        &mut self,
        provider: Option<Rc<dyn InlineHintProvider>>,
        cx: &mut Context<Self>,
    ) {
        self.extras.inline_hint_provider = provider;
        cx.notify();
    }

    /// The inline hint at `position`, in window coordinates, as last painted. `None` before the
    /// first paint and away from every hint.
    pub fn inline_hint_at(&self, position: Point<Pixels>) -> Option<InlineHintHit> {
        let last_layout = self.last_layout.as_ref()?;
        let bounds = self.last_bounds?;
        if !self.input_bounds.contains(&position)
            || self
                .last_gutter_bounds
                .is_some_and(|gutter| gutter.contains(&position))
            || self.sticky_line_at(position).is_some()
        {
            return None;
        }
        let line_height = last_layout.line_height;
        let origin_x = bounds.origin.x + last_layout.text_origin_x;
        for (line, (top, height)) in last_layout.lines.iter().zip(last_layout.row_extents()) {
            let top = bounds.origin.y + top;
            if position.y < top || position.y >= top + height {
                continue;
            }
            let row = ((position.y - top) / line_height).floor() as usize;
            let input_line = line.wrapped_lines.get(row)?;
            let x = origin_x + line.row_x(row, last_layout.content_width);
            let y = top + line_height * row as f32;
            return input_line
                .hint_boxes()
                .into_iter()
                .find(|&(left, width, _)| position.x >= x + left && position.x < x + left + width)
                .map(|(left, width, id)| InlineHintHit {
                    id,
                    bounds: Bounds::new(point(x + left, y), size(width, line_height)),
                });
        }
        None
    }
}

/// The hints of one layout, asked from the provider for the visible lines.
pub(crate) struct LayoutHints {
    /// Sorted by offset, stable.
    hints: Vec<InlineHint>,
    font: Font,
}

impl LayoutHints {
    /// Ask `provider` for the hints of `visible_lines`, once per run of contiguous lines.
    /// `None` when there are none, so layout takes its path without hints.
    pub(crate) fn query(
        provider: &dyn InlineHintProvider,
        text: &Rope,
        visible_lines: &[usize],
        font: Font,
        cx: &App,
    ) -> Option<Self> {
        let mut hints = Vec::new();
        for lines in contiguous_runs(visible_lines) {
            let range = text.line_start_offset(lines.start)
                ..text.line_end_offset(lines.end.saturating_sub(1));
            hints.extend(
                provider
                    .inline_hints(range.clone(), cx)
                    .into_iter()
                    .filter(|hint| range.contains(&hint.offset) || hint.offset == range.end),
            );
        }
        if hints.is_empty() {
            return None;
        }
        hints.sort_by_key(|hint| hint.offset);
        Some(Self { hints, font })
    }

    /// The hints of the line that starts at byte `line_start` and is `line_len` bytes long.
    pub(crate) fn for_line(&self, line_start: usize, line_len: usize) -> &[InlineHint] {
        let start = self.hints.partition_point(|hint| hint.offset < line_start);
        let end = self
            .hints
            .partition_point(|hint| hint.offset <= line_start + line_len);
        self.hints.get(start..end).unwrap_or_default()
    }

    /// Shape the hints of `line_hints` (from [`Self::for_line`]) that are drawn on the wrapped
    /// row covering `row` of `line_text`, which starts at byte `line_start`.
    #[expect(
        clippy::too_many_arguments,
        reason = "one row's placement needs its line, hints, shaping and position inputs"
    )]
    pub(crate) fn place_row(
        &self,
        line_hints: &[InlineHint],
        line_start: usize,
        line_text: &str,
        row: Range<usize>,
        is_last_row: bool,
        font_size: Pixels,
        window: &mut Window,
    ) -> Vec<PlacedHint> {
        let padding = hint_padding(font_size);
        line_hints
            .iter()
            .filter_map(|hint| {
                let local = hint.offset.checked_sub(line_start)?;
                let on_row = row.contains(&local) || (is_last_row && local == row.end);
                if !on_row || !line_text.is_char_boundary(local) || hint.text.is_empty() {
                    return None;
                }
                let run = TextRun {
                    len: hint.text.len(),
                    font: self.font.clone(),
                    color: hint.color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let text =
                    window
                        .text_system()
                        .shape_line(hint.text.clone(), font_size, &[run], None);
                Some(PlacedHint {
                    offset: local - row.start,
                    side: hint.side,
                    width: text.width + padding * 2.,
                    text,
                    background: hint.background,
                    id: hint.id,
                })
            })
            .collect()
    }
}

/// The horizontal padding on each side of a hint.
pub(crate) fn hint_padding(font_size: Pixels) -> Pixels {
    font_size / 4.
}

/// Runs of consecutive line numbers in sorted `lines`, as ranges.
fn contiguous_runs(lines: &[usize]) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut lines = lines.iter().copied().peekable();
    std::iter::from_fn(move || {
        let start = lines.next()?;
        let mut end = start + 1;
        while lines.next_if_eq(&end).is_some() {
            end += 1;
        }
        Some(start..end)
    })
}

#[cfg(test)]
#[path = "inline_hints/tests.rs"]
mod tests;
