//! Cursor, selection, and keyboard motions of the hex view.

use std::ops::Range;

use super::format::{BYTES_PER_ROW, HexPane};

/// A keyboard motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Motion {
    /// One byte back.
    Left,
    /// One byte forward.
    Right,
    /// One row up.
    Up,
    /// One row down.
    Down,
    /// `rows` rows up.
    PageUp(u64),
    /// `rows` rows down.
    PageDown(u64),
    /// First byte of the row.
    RowStart,
    /// Last byte of the row.
    RowEnd,
    /// First byte of the buffer.
    Start,
    /// The append position after the last byte.
    End,
}

/// Where `offset` goes for `motion` in a buffer of `len` bytes. The cursor may stand on the
/// append position `len`, so bytes can be added at the end.
pub(crate) const fn moved(offset: u64, motion: Motion, len: u64) -> u64 {
    let offset = if offset > len { len } else { offset };
    let target = match motion {
        Motion::Left => offset.saturating_sub(1),
        Motion::Right => offset.saturating_add(1),
        Motion::Up => {
            if offset < BYTES_PER_ROW {
                offset
            } else {
                offset - BYTES_PER_ROW
            }
        }
        Motion::Down => {
            let next = offset.saturating_add(BYTES_PER_ROW);
            if next > len { offset } else { next }
        }
        Motion::PageUp(rows) => offset.saturating_sub(rows.saturating_mul(BYTES_PER_ROW)),
        Motion::PageDown(rows) => offset.saturating_add(rows.saturating_mul(BYTES_PER_ROW)),
        Motion::RowStart => offset - offset % BYTES_PER_ROW,
        Motion::RowEnd => offset - offset % BYTES_PER_ROW + (BYTES_PER_ROW - 1),
        Motion::Start => 0,
        Motion::End => len,
    };
    if target > len { len } else { target }
}

/// The cursor of a hex tab: a byte offset, the pane it types into, the half of the byte the
/// next hex digit writes, and the anchor of a selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct HexCursor {
    /// The byte under the cursor (`len` is the append position).
    pub(crate) offset: u64,
    /// The pane that receives typing.
    pub(crate) pane: HexPane,
    /// The next hex digit writes the low half of the byte.
    pub(crate) low_nibble: bool,
    /// The other end of the selection, if one is being made.
    pub(crate) anchor: Option<u64>,
}

impl HexCursor {
    /// Moves to `offset`; with `extend`, the selection grows from where the cursor was.
    pub(crate) const fn move_to(&mut self, offset: u64, extend: bool) {
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.offset);
            }
        } else {
            self.anchor = None;
        }
        self.offset = offset;
        self.low_nibble = false;
    }

    /// The selected bytes in a buffer of `len` bytes: both ends included, so a selection always
    /// covers at least the byte where it started. `None` without a selection.
    pub(crate) fn selection(&self, len: u64) -> Option<Range<u64>> {
        let anchor = self.anchor?;
        let start = anchor.min(self.offset).min(len);
        let end = anchor.max(self.offset).saturating_add(1).min(len);
        (start < end).then_some(start..end)
    }

    /// Keeps the cursor and anchor inside a buffer of `len` bytes.
    pub(crate) fn clamp(&mut self, len: u64) {
        self.offset = self.offset.min(len);
        if let Some(anchor) = self.anchor.as_mut() {
            *anchor = (*anchor).min(len);
        }
        if self.offset == len {
            self.low_nibble = false;
        }
    }
}
