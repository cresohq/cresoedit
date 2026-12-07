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
mod tests {
    use super::*;

    #[test]
    fn a_row_overflows_only_past_its_width() {
        assert!(!row_overflows(&[], 4.0, 0.0));
        assert!(!row_overflows(&[100.0, 100.0], 4.0, 204.0));
        assert!(!row_overflows(&[100.0, 100.0], 4.0, 203.7));
        assert!(row_overflows(&[100.0, 100.0], 4.0, 203.0));
        assert!(row_overflows(&[100.0, 100.0, 100.0], 4.0, 300.0));
    }

    #[test]
    fn a_visible_tab_keeps_the_offset() {
        assert_eq!(reveal_offset(0.0, 100.0, 300.0, 0.0), 0.0);
        assert_eq!(reveal_offset(250.0, 100.0, 300.0, -60.0), -60.0);
    }

    #[test]
    fn a_tab_past_the_right_edge_scrolls_just_far_enough() {
        // Tab spans 400..500, viewport 300 wide: its end lands on the right edge.
        assert_eq!(reveal_offset(400.0, 100.0, 300.0, 0.0), -200.0);
    }

    #[test]
    fn a_tab_past_the_left_edge_scrolls_back_to_its_start() {
        assert_eq!(reveal_offset(104.0, 100.0, 300.0, -350.0), -104.0);
        assert_eq!(reveal_offset(0.0, 100.0, 300.0, -350.0), 0.0);
    }

    #[test]
    fn a_tab_wider_than_the_viewport_aligns_to_its_start() {
        assert_eq!(reveal_offset(200.0, 400.0, 300.0, 0.0), -200.0);
    }

    #[test]
    fn fades_mark_the_edges_that_hide_tabs() {
        assert_eq!(EdgeFades::new(0.0, 0.0), EdgeFades::default());
        assert_eq!(
            EdgeFades::new(0.0, 200.0),
            EdgeFades {
                left: false,
                right: true
            }
        );
        assert_eq!(
            EdgeFades::new(-100.0, 200.0),
            EdgeFades {
                left: true,
                right: true
            }
        );
        assert_eq!(
            EdgeFades::new(-200.0, 200.0),
            EdgeFades {
                left: true,
                right: false
            }
        );
    }
}
