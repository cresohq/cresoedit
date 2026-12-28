//! Sticky scroll: connects the editor's viewport to the pin computation in `creso-core`.
//!
//! The editor draws the pinned lines itself (`sticky_scroll.rs` in `kit/creso-kit-base`), so scrolling rebuilds
//! no view. This module only answers which lines to pin, keeping the chosen scopes until the top
//! display row or the buffer changes.

use std::{cell::Cell, rc::Rc};

use creso_core::sticky_scroll::{StickyScrollCache, pin_tops, pinned_scopes};
use creso_kit::base::input::{
    FoldRange, StickyLine, StickyScroll, StickyScrollKey, StickyScrollProvider,
};

/// The sticky scroll an editor gets when the setting is on: at most `max_lines` pins.
pub(crate) fn sticky_scroll(max_lines: usize) -> StickyScroll {
    let cache: Cell<StickyScrollCache<StickyScrollKey>> = Cell::default();
    let provider: StickyScrollProvider = Rc::new(move |query| {
        let mut current = cache.take();
        let pins = current.pins(query.key, || {
            pinned_scopes(query.scopes, fold_lines, query.rows, max_lines)
        });
        let lines = pin_tops(pins, query.scroll_fraction)
            .map(|(line, top)| StickyLine { line, top })
            .collect();
        cache.set(current);
        lines
    });
    StickyScroll::new(max_lines, provider)
}

const fn fold_lines(range: &FoldRange) -> (usize, usize) {
    (range.start_line, range.end_line)
}

#[cfg(test)]
mod tests {
    use super::sticky_scroll;
    use creso_kit::base::input::{FoldRange, StickyLine, StickyScrollKey, StickyScrollQuery};

    fn key(top_row: usize) -> StickyScrollKey {
        StickyScrollKey {
            top_row,
            display_map_version: 1,
            scopes_version: 1,
            document_revision: 1,
        }
    }

    #[test]
    fn the_provider_pins_enclosing_scopes_and_pushes_the_ending_one_up() {
        let sticky = sticky_scroll(5);
        assert_eq!(sticky.max_lines(), 5);
        let scopes = [FoldRange::new(0, 20), FoldRange::new(2, 6)];
        let provider = sticky.provider();

        let rows: Vec<usize> = (4..11).collect();
        let lines = provider(&StickyScrollQuery {
            scopes: &scopes,
            rows: &rows,
            scroll_fraction: 0.0,
            key: key(4),
        });
        assert_eq!(
            lines,
            vec![
                StickyLine { line: 0, top: 0.0 },
                StickyLine { line: 2, top: 1.0 },
            ]
        );

        // Line 7 is now in row 2: the pin of `2..=6` rides on it.
        let rows: Vec<usize> = (5..12).collect();
        let lines = provider(&StickyScrollQuery {
            scopes: &scopes,
            rows: &rows,
            scroll_fraction: 0.5,
            key: key(5),
        });
        assert_eq!(
            lines,
            vec![
                StickyLine { line: 0, top: 0.0 },
                StickyLine { line: 2, top: 0.5 },
            ]
        );
    }

    #[test]
    fn the_provider_keeps_its_pins_while_the_key_stays_the_same() {
        let sticky = sticky_scroll(5);
        let provider = sticky.provider();
        let scopes = [FoldRange::new(0, 20)];
        let rows: Vec<usize> = (4..11).collect();
        let first = provider(&StickyScrollQuery {
            scopes: &scopes,
            rows: &rows,
            scroll_fraction: 0.0,
            key: key(4),
        });
        // Same key, different input: the cached scopes are reused.
        let again = provider(&StickyScrollQuery {
            scopes: &[],
            rows: &rows,
            scroll_fraction: 0.25,
            key: key(4),
        });
        assert_eq!(first, again);
    }
}
