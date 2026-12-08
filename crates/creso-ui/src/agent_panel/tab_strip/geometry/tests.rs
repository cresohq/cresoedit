//! Tests for the chat tab strip's layout math.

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

/// Four 100 px tabs, 4 px apart: 0..100, 104..204, 208..308, 312..412.
const TABS: [(f32, f32); 4] = [(0.0, 100.0), (104.0, 100.0), (208.0, 100.0), (312.0, 100.0)];
/// How far the 412 px row scrolls in a 250 px viewport.
const MAX: f32 = 162.0;
/// A long row, so a step is not clamped.
const FAR: f32 = 1_000.0;

#[test]
fn forward_brings_the_first_cut_off_tab_to_the_left_edge() {
    // 0..250 visible: the tab at 208..308 is cut off and moves 20 px from the left edge.
    assert_eq!(
        step_offset(&TABS, 250.0, 0.0, FAR, ScrollStep::Forward, 20.0),
        -188.0
    );
    assert_eq!(
        step_offset(&TABS, 250.0, -50.0, FAR, ScrollStep::Forward, 20.0),
        -188.0
    );
}

#[test]
fn back_brings_the_last_cut_off_tab_to_the_right_edge() {
    // 300..550 visible: the tab at 312..412 sits under the left fade and moves to end 20 px
    // before the right edge.
    assert_eq!(
        step_offset(&TABS, 250.0, -300.0, FAR, ScrollStep::Back, 20.0),
        -182.0
    );
    // 330..580 visible: the tab at 312..412 is cut off at the left edge.
    assert_eq!(
        step_offset(&TABS, 250.0, -330.0, FAR, ScrollStep::Back, 20.0),
        -182.0
    );
    // 250..400 visible in a 150 px viewport.
    assert_eq!(
        step_offset(&TABS, 150.0, -250.0, FAR, ScrollStep::Back, 20.0),
        -178.0
    );
}

#[test]
fn steps_stay_within_the_row() {
    assert_eq!(
        step_offset(&TABS, 250.0, 0.0, MAX, ScrollStep::Forward, 20.0),
        -MAX
    );
    assert_eq!(
        step_offset(&TABS, 250.0, -MAX, MAX, ScrollStep::Forward, 20.0),
        -MAX
    );
    assert_eq!(
        step_offset(&TABS, 250.0, -MAX, MAX, ScrollStep::Back, 20.0),
        0.0
    );
    assert_eq!(
        step_offset(&TABS, 250.0, 0.0, MAX, ScrollStep::Back, 20.0),
        0.0
    );
    assert_eq!(
        step_offset(&[], 250.0, 0.0, 0.0, ScrollStep::Forward, 20.0),
        0.0
    );
}

#[test]
fn a_tab_wider_than_the_viewport_steps_one_viewport() {
    let wide = [(0.0, 600.0), (604.0, 100.0)];
    // Aligning the wide tab to the edge again would not move the row.
    assert_eq!(
        step_offset(&wide, 200.0, 0.0, 504.0, ScrollStep::Forward, 0.0),
        -200.0
    );
    assert_eq!(
        step_offset(&wide, 200.0, -400.0, 504.0, ScrollStep::Back, 0.0),
        -200.0
    );
}

#[test]
fn a_tab_under_an_edge_fade_counts_as_hidden() {
    // 0..250 visible: the tab at 132..240 fits but sits under the right fade, so it is brought to
    // the left edge instead of being skipped.
    let tabs = [(0.0, 128.0), (132.0, 108.0), (244.0, 100.0)];
    assert_eq!(
        step_offset(&tabs, 250.0, 0.0, FAR, ScrollStep::Forward, 20.0),
        -112.0
    );
}
