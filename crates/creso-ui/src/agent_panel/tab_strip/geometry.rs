//! Layout math for the dock's chat tab strip, free of GPUI so it can be tested.
//!
//! Positions are logical pixels. Scroll offsets follow GPUI: `0` shows the first tab, and the
//! offset grows more negative as the row scrolls right, down to `-max_offset`.

/// Slack for sub-pixel layout rounding, so a row that fits exactly does not count as overflowing.
const EPSILON: f32 = 0.5;

/// Whether tabs of these widths, `gap` apart, need more than one row of `available` width.
pub(super) fn row_overflows(widths: &[f32], gap: f32, available: f32) -> bool {
    let content: f32 = widths
        .iter()
        .enumerate()
        .map(|(index, width)| if index == 0 { *width } else { width + gap })
        .sum();
    content > available + EPSILON
}

/// The scroll offset that shows a tab fully with the least movement from `offset`.
///
/// `item_start` is the tab's distance from the start of the row (unscrolled), `viewport_width`
/// the visible width. A tab wider than the viewport is aligned to its start.
pub(super) fn reveal_offset(
    item_start: f32,
    item_width: f32,
    viewport_width: f32,
    offset: f32,
) -> f32 {
    let visible_start = -offset;
    let visible_end = visible_start + viewport_width;
    let item_end = item_start + item_width;
    if item_width > viewport_width || item_start < visible_start {
        -item_start
    } else if item_end > visible_end {
        viewport_width - item_end
    } else {
        offset
    }
}

/// The direction a scroll button moves the row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScrollStep {
    /// Towards the first tab (the left button).
    Back,
    /// Towards the last tab (the right button).
    Forward,
}

/// The scroll offset after a click on a scroll button: one page of tabs in `step`'s direction.
///
/// `tabs` holds each tab's `(start, width)` from the start of the unscrolled row. A tab counts as
/// cut off when it reaches into the `inset` along an edge, where the edge fade covers it. Forward
/// brings the first tab cut off at the right edge to the left edge, Back the last tab cut off at
/// the left edge to the right edge, each `inset` away from that edge.
/// When that would not move the row (a tab wider than the viewport), it moves one viewport
/// instead. The result stays within `[-max_offset, 0]`.
pub(super) fn step_offset(
    tabs: &[(f32, f32)],
    viewport_width: f32,
    offset: f32,
    max_offset: f32,
    step: ScrollStep,
    inset: f32,
) -> f32 {
    let visible_start = -offset;
    let visible_end = visible_start + viewport_width;
    let target = match step {
        ScrollStep::Forward => tabs
            .iter()
            .find(|(start, width)| start + width > visible_end - inset + EPSILON)
            .map(|(start, _)| inset - start)
            .filter(|target| *target < offset - EPSILON)
            .unwrap_or(offset - viewport_width),
        ScrollStep::Back => tabs
            .iter()
            .rev()
            .find(|(start, _)| *start < visible_start + inset - EPSILON)
            .map(|(start, width)| viewport_width - inset - (start + width))
            .filter(|target| *target > offset + EPSILON)
            .unwrap_or(offset + viewport_width),
    };
    target.clamp(-max_offset.max(0.0), 0.0)
}

/// Which edges of a horizontally scrolled row hide tabs.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct EdgeFades {
    pub(super) left: bool,
    pub(super) right: bool,
}

impl EdgeFades {
    pub(super) fn new(offset: f32, max_offset: f32) -> Self {
        Self {
            left: offset < -EPSILON,
            right: -offset < max_offset - EPSILON,
        }
    }
}

#[cfg(test)]
mod tests;
