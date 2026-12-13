//! Following text edits by parsing only the records they touched.

use super::parse::parse_chunks;
use super::{MAX_PATCH_BYTES, Table, rope_slice};
use creso_core::Rope;

impl Table {
    /// Follows one edit that replaced the bytes `start..old_end` with what is now
    /// `start..new_end` in `rope` (the text after the edit).
    ///
    /// The records around the edit are parsed again, from the start of the first one it
    /// touches to the next record boundary after it, and every later record moves by the
    /// change in length. Returns `false`, leaving the table as it was, when that is not
    /// enough: the edit opened or closed a quote that changes the rest of the text, or the
    /// region is larger than [`MAX_PATCH_BYTES`]. The caller then parses the whole text.
    pub(crate) fn patch(
        &mut self,
        start: usize,
        old_end: usize,
        new_end: usize,
        rope: &Rope,
    ) -> bool {
        let (Ok(old), Ok(new)) = (isize::try_from(old_end), isize::try_from(new_end)) else {
            return false;
        };
        if old_end < start || new_end < start || new_end > rope.len() {
            return false;
        }
        let delta = new - old;
        let moved = |offset: usize| offset.checked_add_signed(delta);
        let count = self.records.len();
        let first = self
            .records
            .partition_point(|record| record.start() <= start)
            .saturating_sub(1);
        let region_start = self.records.get(first).map_or(0, super::Record::start);
        let mut last = self
            .records
            .partition_point(|record| record.end() < old_end)
            .clamp(first, count.saturating_sub(1));
        let end_of = |index: usize| {
            self.records
                .get(index)
                .map_or(Some(rope.len()), |record| moved(record.end()))
        };
        let mut region_end = end_of(last);
        // The region must end at a record boundary of the new text: just after a line break
        // or at the end of the text.
        while let Some(end) = region_end {
            let boundary = end == 0 || end >= rope.len() || rope.get_byte(end - 1) == Some(b'\n');
            if boundary {
                break;
            }
            last += 1;
            region_end = end_of(last);
        }
        let Some(region_end) = region_end.map(|end| end.min(rope.len())) else {
            return false;
        };
        if region_end < region_start || region_end - region_start > MAX_PATCH_BYTES {
            return false;
        }
        let Some(slice) = rope_slice(rope, region_start..region_end) else {
            return false;
        };
        let Ok(parsed) = parse_chunks(slice.chunks(), region_start, self.delimiter()) else {
            return false;
        };
        // An open quote at a line break would swallow the records after the region.
        if parsed.open_quote && region_end < rope.len() {
            return false;
        }
        if region_end >= rope.len() {
            self.open_quote = parsed.open_quote;
        }
        let replaced = if count == 0 {
            0..0
        } else {
            first..(last + 1).min(count)
        };
        let after = replaced.start + parsed.records.len();
        self.records.splice(replaced, parsed.records);
        for record in self.records.iter_mut().skip(after) {
            record.shift(delta);
        }
        self.count_columns();
        true
    }
}
