//! Layout of the card stack that follows the cursor while Explorer entries are dragged.
//!
//! Everything here is plain arithmetic on logical pixels, so the stack can be tested without
//! a window. Offsets are relative to the drag view's origin, which GPUI places at the grabbed
//! row's top-left corner when the drag starts and then moves with the cursor.

use std::path::{Path, PathBuf};

/// Most cards drawn in the stack; more entries add a count badge to the top card.
pub(crate) const MAX_STACK_CARDS: usize = 3;
/// How far each card behind the top one sits down and to the right, in pixels.
pub(crate) const STACK_STEP: f32 = 4.0;
/// How far the top card's left edge ends up left of the cursor, in pixels.
pub(crate) const CURSOR_INSET_X: f32 = 14.0;

/// A position relative to the drag view's origin, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Offset {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

impl Offset {
    pub(crate) const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// The point `t` of the way from `self` to `to` (`0.0` is `self`, `1.0` is `to`).
    pub(crate) fn lerp(self, to: Self, t: f32) -> Self {
        Self {
            x: (to.x - self.x).mul_add(t, self.x),
            y: (to.y - self.y).mul_add(t, self.y),
        }
    }
}

/// Which dragged entries become cards, top card first, as indices into `paths`.
///
/// The grabbed entry is on top; when it is not among `paths`, the first entry is. The cards
/// behind it are the next entries in drag order, up to [`MAX_STACK_CARDS`] in all.
pub(crate) fn stack_entries(paths: &[PathBuf], grabbed: &Path) -> Vec<usize> {
    if paths.is_empty() {
        return Vec::new();
    }
    let top = paths.iter().position(|path| path == grabbed).unwrap_or(0);
    std::iter::once(top)
        .chain((0..paths.len()).filter(|&index| index != top))
        .take(MAX_STACK_CARDS)
        .collect()
}

/// The count badge on the top card: the number of dragged entries once there are more than
/// cards.
pub(crate) fn badge_text(total: usize) -> Option<String> {
    (total > MAX_STACK_CARDS).then(|| total.to_string())
}

/// Where the card `depth` places behind the top one sits relative to the top card.
pub(crate) fn card_offset(depth: usize) -> Offset {
    let depth = u16::try_from(depth.min(MAX_STACK_CARDS)).unwrap_or(0);
    let step = f32::from(depth) * STACK_STEP;
    Offset::new(step, step)
}

/// Where the top card comes to rest: its left edge just left of the cursor, vertically
/// centered on it. `cursor` is the cursor relative to the drag view's origin.
pub(crate) fn stack_anchor(cursor: Offset, card_height: f32) -> Offset {
    Offset::new(cursor.x - CURSOR_INSET_X, cursor.y - card_height / 2.0)
}

/// The Explorer's geometry when the drag starts, in window pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DragOrigin {
    /// Index of the grabbed row in the Explorer's rows.
    pub(crate) grabbed_row: usize,
    /// Top edge of the grabbed row.
    pub(crate) grabbed_top: f32,
    pub(crate) row_height: f32,
    /// Top and bottom edges of the scrolled list's visible area.
    pub(crate) viewport_top: f32,
    pub(crate) viewport_bottom: f32,
}

impl DragOrigin {
    /// How far `row`'s top edge is below the grabbed row's, or `None` when the row is not
    /// at least partly visible. An empty viewport (the list was never laid out) hides nothing.
    fn visible_row_dy(&self, row: usize) -> Option<f32> {
        let distance = f32::from(u16::try_from(row.abs_diff(self.grabbed_row)).ok()?);
        let dy = if row < self.grabbed_row {
            -distance * self.row_height
        } else {
            distance * self.row_height
        };
        let top = self.grabbed_top + dy;
        let unknown_viewport = self.viewport_bottom <= self.viewport_top;
        let visible = top + self.row_height > self.viewport_top && top < self.viewport_bottom;
        (unknown_viewport || visible).then_some(dy)
    }
}

/// One card as the layout needs it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CardSource {
    /// The entry's row in the Explorer, or `None` when it has none (inside a collapsed folder).
    pub(crate) row: Option<usize>,
    /// Horizontal position of the row's content (icon) inside the row.
    pub(crate) content_x: f32,
}

/// Where a card starts and where it comes to rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CardPlacement {
    pub(crate) start: Offset,
    pub(crate) end: Offset,
}

/// Places the cards, top card first (as ordered by [`stack_entries`]).
///
/// Each card starts over its row with its icon where the row's icon is (`card_inset` is the
/// distance from the card's edge to its icon). Cards whose rows are scrolled out of view, or
/// that have no row, start where the top card starts. All of them end stacked under the
/// cursor.
pub(crate) fn place_cards(
    origin: &DragOrigin,
    cursor: Offset,
    card_height: f32,
    card_inset: f32,
    cards: &[CardSource],
) -> Vec<CardPlacement> {
    let row_start = |card: &CardSource| {
        let dy = origin.visible_row_dy(card.row?)?;
        Some(Offset::new(card.content_x - card_inset, dy))
    };
    let top_start = cards.first().and_then(row_start).unwrap_or_default();
    let anchor = stack_anchor(cursor, card_height);
    cards
        .iter()
        .enumerate()
        .map(|(depth, card)| {
            let step = card_offset(depth);
            CardPlacement {
                start: row_start(card).unwrap_or(top_start),
                end: Offset::new(anchor.x + step.x, anchor.y + step.y),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
