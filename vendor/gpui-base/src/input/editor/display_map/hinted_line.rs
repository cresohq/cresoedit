//! CresoEdit patch: a shaped row with inline hints between its bytes.
//!
//! The row keeps its single [`ShapedLine`], shaped from the buffer text alone, so tab stops,
//! ligatures and kerning are exactly those of a row without hints. Hints only open gaps: every
//! x after a gap moves right by the gap's width, and the text is painted in segments between
//! the gaps, each shifted and clipped to its own bytes.
use gpui::{
    App, Bounds, ContentMask, Hsla, Pixels, Point, ShapedLine, SharedString, TextAlign, Window,
    fill, point, px,
};

use crate::input::InlineHintSide;

/// A hint placed on a row, shaped and measured.
pub(crate) struct PlacedHint {
    /// Byte offset local to the row.
    pub(crate) offset: usize,
    pub(crate) side: InlineHintSide,
    pub(crate) text: ShapedLine,
    /// The hint's box: its text and the padding on both sides.
    pub(crate) width: Pixels,
    pub(crate) background: Option<Hsla>,
    pub(crate) id: u64,
}

pub(crate) struct HintedLine {
    line: ShapedLine,
    /// Sorted by offset; at one offset `After` hints come before `Before` hints, each in the
    /// provider's order.
    hints: Vec<PlacedHint>,
    padding: Pixels,
    hints_width: Pixels,
}

/// The visual order of hints at one offset: those that follow the text before come first.
fn side_rank(side: InlineHintSide) -> u8 {
    match side {
        InlineHintSide::After => 0,
        InlineHintSide::Before => 1,
    }
}

impl HintedLine {
    pub(crate) fn new(line: ShapedLine, mut hints: Vec<PlacedHint>, padding: Pixels) -> Self {
        let len = line.len;
        hints.retain(|hint| hint.offset <= len);
        // Stable: hints at the same offset and side keep the provider's order.
        hints.sort_by_key(|hint| (hint.offset, side_rank(hint.side)));
        let hints_width = hints.iter().map(|hint| hint.width).sum();
        Self {
            line,
            hints,
            padding,
            hints_width,
        }
    }

    pub(crate) fn text(&self) -> &SharedString {
        &self.line.text
    }

    pub(crate) fn width(&self) -> Pixels {
        self.line.width + self.hints_width
    }

    /// The width of the hints at offsets before `ix`, plus those at `ix` that stand left of a
    /// caret there: a caret at `ix` stands directly after the preceding text when an `After`
    /// hint is at `ix`, and directly before the following text otherwise.
    fn shift_for_index(&self, ix: usize) -> Pixels {
        let mut shift = px(0.);
        let mut has_after = false;
        let mut before = px(0.);
        for hint in &self.hints {
            if hint.offset < ix {
                shift += hint.width;
            } else if hint.offset == ix {
                match hint.side {
                    InlineHintSide::After => has_after = true,
                    InlineHintSide::Before => before += hint.width,
                }
            } else {
                break;
            }
        }
        if has_after { shift } else { shift + before }
    }

    pub(crate) fn x_for_index(&self, ix: usize) -> Pixels {
        self.line.x_for_index(ix) + self.shift_for_index(ix)
    }

    /// The x of the text's own start and end of the character at `ix` that is `len` bytes long,
    /// without the hints that stand right after it.
    pub(crate) fn char_x_range(&self, ix: usize, len: usize) -> (Pixels, Pixels) {
        // The character is drawn after every hint at its offset.
        let shift: Pixels = self
            .hints
            .iter()
            .take_while(|hint| hint.offset <= ix)
            .map(|hint| hint.width)
            .sum();
        let start = self.line.x_for_index(ix);
        let end = self.line.x_for_index(ix + len);
        (start + shift, end + shift)
    }

    /// The gaps the hints open: their offset, the x the gap starts at (with the gaps before
    /// it) and its width, in text order.
    fn gaps(&self) -> impl Iterator<Item = (usize, Pixels, Pixels)> + '_ {
        let mut hints = self.hints.iter().peekable();
        let mut shift = px(0.);
        std::iter::from_fn(move || {
            let first = hints.next()?;
            let offset = first.offset;
            let mut width = first.width;
            while let Some(hint) = hints.next_if(|hint| hint.offset == offset) {
                width += hint.width;
            }
            let start = self.line.x_for_index(offset) + shift;
            shift += width;
            Some((offset, start, width))
        })
    }

    pub(crate) fn closest_index_for_x(&self, x: Pixels) -> usize {
        let mut shift = px(0.);
        let mut previous = 0;
        for (offset, start, width) in self.gaps() {
            if x < start {
                return self
                    .line
                    .closest_index_for_x(x - shift)
                    .clamp(previous, offset);
            }
            if x < start + width {
                return offset;
            }
            shift += width;
            previous = offset;
        }
        self.line
            .closest_index_for_x(x - shift)
            .clamp(previous, self.line.len)
    }

    pub(crate) fn index_for_x(&self, x: Pixels) -> Option<usize> {
        if x < px(0.) {
            return None;
        }
        let mut shift = px(0.);
        for (offset, start, width) in self.gaps() {
            if x < start {
                return self.line.index_for_x(x - shift);
            }
            if x < start + width {
                return Some(offset);
            }
            shift += width;
        }
        self.line.index_for_x(x - shift)
    }

    /// The x, width and id of each hint's box, in text order.
    pub(crate) fn hint_boxes(&self) -> impl Iterator<Item = (Pixels, Pixels, u64)> + '_ {
        // Every earlier hint stands left of this one.
        let mut before = px(0.);
        self.hints.iter().map(move |hint| {
            let x = self.line.x_for_index(hint.offset) + before;
            before += hint.width;
            (x, hint.width, hint.id)
        })
    }

    /// Paints the text's backgrounds, then the hints' backgrounds.
    pub(crate) fn paint_background(
        &self,
        pos: Point<Pixels>,
        height: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.paint_segments(pos, window, |line, origin, window| {
            let _ = line.paint_background(origin, height, TextAlign::Left, None, window, cx);
        });
        let inset = height * 0.1;
        for (hint, (x, width, _)) in self.hints.iter().zip(self.hint_boxes()) {
            if let Some(color) = hint.background {
                let bounds = Bounds::from_corners(
                    point(pos.x + x, pos.y + inset),
                    point(pos.x + x + width, pos.y + height - inset),
                );
                window.paint_quad(fill(bounds, color).corner_radii(self.padding));
            }
        }
    }

    /// Paints the text, then the hints' text.
    pub(crate) fn paint(
        &self,
        pos: Point<Pixels>,
        height: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.paint_segments(pos, window, |line, origin, window| {
            let _ = line.paint(origin, height, TextAlign::Left, None, window, cx);
        });
        for (hint, (x, _, _)) in self.hints.iter().zip(self.hint_boxes()) {
            let origin = point(pos.x + x + self.padding, pos.y);
            let _ = hint
                .text
                .paint(origin, height, TextAlign::Left, None, window, cx);
        }
    }

    /// Paints the row's text once per run of bytes between two gaps, shifted by the gaps before
    /// it and clipped to that run, so nothing the text draws (glyphs, underlines, backgrounds)
    /// reaches into a hint.
    fn paint_segments(
        &self,
        pos: Point<Pixels>,
        window: &mut Window,
        mut paint: impl FnMut(&ShapedLine, Point<Pixels>, &mut Window),
    ) {
        let outer = window.content_mask().bounds;
        let mut left = outer.left();
        let mut shift = px(0.);
        let gaps: Vec<_> = self.gaps().collect();
        for ix in 0..=gaps.len() {
            let right = gaps
                .get(ix)
                .map_or(outer.right(), |&(_, start, _)| pos.x + start);
            if right > left {
                let mask = ContentMask {
                    bounds: Bounds::from_corners(
                        point(left, outer.top()),
                        point(right, outer.bottom()),
                    ),
                };
                window.with_content_mask(Some(mask), |window| {
                    paint(&self.line, pos + point(shift, px(0.)), window);
                });
            }
            if let Some(&(_, start, width)) = gaps.get(ix) {
                left = pos.x + start + width;
                shift += width;
            }
        }
    }
}
