//! Which Explorer rows are drawn while the inline create/rename input is open.
//!
//! The input lives in a plain scrolling column instead of the virtual list, so this module
//! keeps that column virtual by hand: only the rows near the viewport are built, gaps become
//! fixed-height spacers, and the input row is always kept so it stays focused and editable.

use std::ops::Range;

use creso_kit::{Pixels, Window, rems};

use super::indent::TREE_ROW_HEIGHT_REMS;
use crate::workspace::sidebar::InlinePromptPlacement;

/// Rows built beyond each edge of the viewport, so a fast scroll shows no blank band.
const OVERSCAN_ROWS: usize = 8;

/// The height of one Explorer row in pixels.
pub(crate) fn tree_row_height(window: &Window) -> Pixels {
    rems(TREE_ROW_HEIGHT_REMS).to_pixels(window.rem_size())
}

/// One entry of the column with the inline input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PromptListItem {
    /// The tree row at this index of the visible rows.
    Row(usize),
    /// The inline input; for a rename, it replaces the tree row at this index.
    Prompt { replaces: Option<usize> },
}

/// What the column draws, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PromptListSlot {
    /// Empty space for this many rows that are not built.
    Gap(usize),
    Item(PromptListItem),
}

/// The number of entries in the column: the rows plus an inserted create row.
pub(super) const fn prompt_list_len(rows: usize, placement: InlinePromptPlacement) -> usize {
    if placement.replaces_row {
        rows
    } else {
        rows.saturating_add(1)
    }
}

/// Maps a column position to the tree row or the input drawn there.
pub(super) fn prompt_list_item(
    position: usize,
    placement: InlinePromptPlacement,
) -> PromptListItem {
    match position.cmp(&placement.index) {
        std::cmp::Ordering::Less => PromptListItem::Row(position),
        std::cmp::Ordering::Equal => PromptListItem::Prompt {
            replaces: placement.replaces_row.then_some(position),
        },
        std::cmp::Ordering::Greater if placement.replaces_row => PromptListItem::Row(position),
        std::cmp::Ordering::Greater => PromptListItem::Row(position - 1),
    }
}

/// The column positions that intersect the viewport, plus [`OVERSCAN_ROWS`] on each side.
///
/// `scroll_top` is how far the column is scrolled down; all lengths are in pixels.
pub(super) fn visible_positions(
    len: usize,
    row_height: f32,
    scroll_top: f32,
    viewport: f32,
) -> Range<usize> {
    if len == 0 || row_height <= 0.0 || !row_height.is_finite() {
        return 0..len;
    }
    let first = rows_in(scroll_top.max(0.0), row_height);
    let last = rows_in(scroll_top.max(0.0) + viewport.max(0.0), row_height).saturating_add(1);
    let start = first.saturating_sub(OVERSCAN_ROWS).min(len);
    let end = last.saturating_add(OVERSCAN_ROWS).min(len).max(start);
    start..end
}

/// How many whole rows of `row_height` fit in `length`.
fn rows_in(length: f32, row_height: f32) -> usize {
    let rows = (length / row_height).floor();
    if !rows.is_finite() || rows <= 0.0 {
        return 0;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "finite and positive; `as` saturates and a partly covered row does not count"
    )]
    let rows = rows as usize;
    rows
}

/// The column's slots: the `visible` positions plus the input row at `pinned`, with every
/// other run of positions folded into one [`PromptListSlot::Gap`].
pub(super) fn prompt_list_slots(
    len: usize,
    visible: Range<usize>,
    pinned: usize,
    placement: InlinePromptPlacement,
) -> Vec<PromptListSlot> {
    let mut slots = Vec::with_capacity(visible.len().saturating_add(4));
    let mut next = 0;
    let mut push_position = |slots: &mut Vec<PromptListSlot>, position: usize| {
        if position > next {
            slots.push(PromptListSlot::Gap(position - next));
        }
        slots.push(PromptListSlot::Item(prompt_list_item(position, placement)));
        next = position.saturating_add(1);
    };
    if pinned < visible.start && pinned < len {
        push_position(&mut slots, pinned);
    }
    for position in visible.clone() {
        push_position(&mut slots, position);
    }
    if pinned >= visible.end && pinned < len {
        push_position(&mut slots, pinned);
    }
    if len > next {
        slots.push(PromptListSlot::Gap(len - next));
    }
    slots
}

/// The scroll offset that brings the row at `index` fully into view with the least movement.
pub(crate) fn reveal_scroll_top(
    scroll_top: f32,
    viewport: f32,
    index: usize,
    row_height: f32,
) -> f32 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "row offsets only need pixel precision"
    )]
    let top = index as f32 * row_height;
    let bottom = top + row_height;
    if top < scroll_top || viewport <= 0.0 {
        top
    } else if bottom > scroll_top + viewport {
        (bottom - viewport).max(0.0)
    } else {
        scroll_top
    }
}

#[cfg(test)]
mod tests;
