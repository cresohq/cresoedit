//! Bookkeeping that lets editor → document syncs adopt the editor rope in O(1).
//!
//! Documents store `\n`-only text. The editor keeps whatever was typed or pasted, including `\r`.
//! Scanning a large rope for `\r` on every keystroke would cost a full pass over the text, so this
//! tracker proves the rope is still `\n`-only from the edits reported since the last sync instead.

use creso_core::Rope;

/// Tracks whether the editor rope is provably free of carriage returns.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LineFeedTracker {
    /// The editor rope matched the (normalized) document text after the last sync.
    editor_matches_document: bool,
    /// At least one edit batch was reported since the last sync.
    edits_seen: bool,
    /// An edit since the last sync inserted (or may have inserted) a carriage return.
    edits_inserted_cr: bool,
}

impl Default for LineFeedTracker {
    /// Editors are created from normalized document text, so they start out matching.
    fn default() -> Self {
        Self {
            editor_matches_document: true,
            edits_seen: false,
            edits_inserted_cr: false,
        }
    }
}

impl LineFeedTracker {
    /// Records one reported edit whose inserted text is `rope_after[start..new_end]`.
    pub(crate) fn record_edit(&mut self, rope_after: &Rope, start: usize, new_end: usize) {
        self.edits_seen = true;
        // `try_slice` in this ropey beta still panics on out-of-bounds indices, so bound-check
        // first and treat anything unexpected as "may contain `\r`".
        let in_bounds = start <= new_end && new_end <= rope_after.len();
        let inserted_cr = !in_bounds
            || rope_after
                .try_slice(start..new_end)
                .map_or(true, |inserted| {
                    inserted
                        .chunks()
                        .any(|chunk| chunk.as_bytes().contains(&b'\r'))
                });
        self.edits_inserted_cr |= inserted_cr;
    }

    /// Returns `true` when the current editor rope is proven `\n`-only without scanning it.
    pub(crate) const fn known_lf_only(self) -> bool {
        self.editor_matches_document && self.edits_seen && !self.edits_inserted_cr
    }

    /// Resets the per-sync state after the document adopted (`adopted = true`) or normalized the
    /// editor rope.
    pub(crate) const fn finish_sync(&mut self, adopted: bool) {
        self.editor_matches_document = adopted;
        self.edits_seen = false;
        self.edits_inserted_cr = false;
    }
}

#[cfg(test)]
mod tests {
    use super::LineFeedTracker;
    use creso_core::Rope;

    #[test]
    fn plain_edits_are_known_lf_only() {
        let mut tracker = LineFeedTracker::default();
        assert!(!tracker.known_lf_only(), "no edit reported yet");
        let after = Rope::from_str("ab\nc");
        tracker.record_edit(&after, 1, 3);
        assert!(tracker.known_lf_only());
        tracker.finish_sync(true);
        assert!(!tracker.known_lf_only());
    }

    #[test]
    fn inserted_carriage_returns_force_a_scan_until_the_editor_matches_again() {
        let mut tracker = LineFeedTracker::default();
        let pasted = Rope::from_str("a\r\nb");
        tracker.record_edit(&pasted, 0, 4);
        assert!(!tracker.known_lf_only());
        tracker.finish_sync(false);

        // The editor still holds `\r`, so later clean edits cannot skip the scan.
        let typed = Rope::from_str("a\r\nbx");
        tracker.record_edit(&typed, 4, 5);
        assert!(!tracker.known_lf_only());
        tracker.finish_sync(true);

        tracker.record_edit(&Rope::from_str("y"), 0, 1);
        assert!(tracker.known_lf_only());
    }

    #[test]
    fn out_of_range_edits_are_treated_as_unknown() {
        let mut tracker = LineFeedTracker::default();
        tracker.record_edit(&Rope::from_str("ab"), 1, 9);
        assert!(!tracker.known_lf_only());
    }
}
