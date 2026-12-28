//! Layout checks for `MAX_AGENT_DOCK_WIDTH` (#161): at the widest dock, four chat tabs fit into
//! one row, at every interface zoom step.
//!
//! These count no renders; they reuse the headless workspace of the render-count scenarios to
//! measure the real tab layout.

use creso_core::{MAX_AGENT_DOCK_WIDTH, MAX_UI_SCALE, MIN_UI_SCALE, UI_SCALE_STEP};
use creso_kit::{Bounds, Pixels, TestAppContext, VisualTestContext, px};

use super::super::fixture::{Harness, OpenFile};

/// Slack for sub-pixel layout rounding when comparing tab edges.
const EPSILON: f32 = 0.5;

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn four_expanded_chat_tabs_fit_in_one_row(cx: &TestAppContext) {
    // More than four chats, so the strip overflows and shows its layout chevron.
    let harness = boot_at_max_width("four_expanded_chat_tabs_fit_in_one_row", false, 6, cx);
    for_each_ui_scale(&harness, cx, |scale, cx| {
        // The active tab is 1px narrower than the others: check with it among the four, and
        // with four inactive tabs.
        for active in [0, 5] {
            select_chat(&harness, active, cx);
            let (tabs, overflows) = chat_tabs(&harness, cx);
            let context = format!("zoom {scale:.1}, active tab {active}: {tabs:?}");
            assert!(overflows, "the strip does not overflow ({context})");
            let first_row = tabs.first().map_or(px(0.0), Bounds::top);
            assert_eq!(tabs.len(), 6, "{context}");
            for tab in tabs.iter().take(4) {
                assert!(
                    (f32::from(tab.top() - first_row)).abs() < EPSILON,
                    "a tab of the first four wrapped ({context})"
                );
            }
            assert!(
                tabs.get(4).is_some_and(|tab| tab.top() > first_row),
                "the fifth tab did not wrap ({context})"
            );
        }
    });
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn four_compact_chat_tabs_fit_without_scrolling(cx: &TestAppContext) {
    let harness = boot_at_max_width("four_compact_chat_tabs_fit_without_scrolling", true, 4, cx);
    for_each_ui_scale(&harness, cx, |scale, cx| {
        let (tabs, overflows) = chat_tabs(&harness, cx);
        let (row, offset) = harness.read_workspace(cx, |workspace, cx| {
            workspace.agent_panel.read(cx).chat_tab_row_for_perf(cx)
        });
        let context = format!("zoom {scale:.1}: row {row:?}, tabs {tabs:?}");
        assert!(!overflows, "the row overflows ({context})");
        assert_eq!(tabs.len(), 4, "{context}");
        assert!(
            offset.abs() < px(EPSILON),
            "the row is scrolled ({context})"
        );
        assert!(
            tabs.iter()
                .all(|tab| f32::from(tab.right() - row.right()) < EPSILON),
            "a tab reaches past the row ({context})"
        );
    });
}

/// Boots the dock at its widest at the smallest zoom, with `chats` chats in the given view.
fn boot_at_max_width(scenario: &str, compact: bool, chats: usize, cx: &TestAppContext) -> Harness {
    let harness = Harness::boot_with(
        scenario,
        OpenFile::Main,
        |config| {
            config.agent_chat_tabs_compact = compact;
            config.agent_dock_width = MAX_AGENT_DOCK_WIDTH;
            config.ui_scale = MIN_UI_SCALE;
        },
        cx,
    );
    let mut added = false;
    harness.update_workspace(cx, |workspace, _, cx| {
        added = workspace
            .agent_panel
            .update(cx, |panel, cx| panel.add_idle_chats_for_perf(chats, cx));
    });
    assert!(added, "the agent dock has no project or provider");
    settle(&harness, cx);
    harness
}

/// Runs `check` at every zoom step from the smallest to the largest.
fn for_each_ui_scale(
    harness: &Harness,
    cx: &TestAppContext,
    mut check: impl FnMut(f32, &TestAppContext),
) {
    let mut scale = harness.read_workspace(cx, |workspace, _| workspace.config.ui_scale);
    assert!((scale - MIN_UI_SCALE).abs() < f32::EPSILON, "zoom {scale}");
    loop {
        let width = harness.read_workspace(cx, |workspace, _| workspace.config.agent_dock_width);
        assert!(
            (width - MAX_AGENT_DOCK_WIDTH).abs() < f32::EPSILON,
            "dock width {width}"
        );
        check(scale, cx);
        if scale >= MAX_UI_SCALE - f32::EPSILON {
            break;
        }
        harness.update_workspace(cx, |workspace, window, cx| {
            workspace.adjust_ui_scale(UI_SCALE_STEP, window, cx);
        });
        settle(harness, cx);
        let next = harness.read_workspace(cx, |workspace, _| workspace.config.ui_scale);
        assert!(next > scale, "zoom did not grow from {scale}");
        scale = next;
    }
}

fn select_chat(harness: &Harness, index: usize, cx: &TestAppContext) {
    let mut selected = false;
    harness.update_workspace(cx, |workspace, _, cx| {
        selected = workspace
            .agent_panel
            .update(cx, |panel, cx| panel.select_chat_for_perf(index, cx));
    });
    assert!(selected, "no chat at {index}");
    settle(harness, cx);
}

fn chat_tabs(harness: &Harness, cx: &TestAppContext) -> (Vec<Bounds<Pixels>>, bool) {
    harness.read_workspace(cx, |workspace, cx| {
        workspace.agent_panel.read(cx).chat_tabs_for_perf(cx)
    })
}

/// Draws full frames until the strip's measurement (one extra frame when the overflow changes)
/// has caught up with the layout.
fn settle(harness: &Harness, cx: &TestAppContext) {
    let mut window_cx = VisualTestContext::from_window(harness.window, cx);
    for _ in 0..3 {
        window_cx.update(|window, _| window.refresh());
        window_cx.run_until_parked();
    }
}
