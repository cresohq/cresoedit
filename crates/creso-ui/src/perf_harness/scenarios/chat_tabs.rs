//! Scrolling the agent chat lists: the dock's Compact tab row renders only the strip (#115), and
//! the fullscreen sidebar's active chats scroll without any render (#118).
//!
//! Paging the tab row with its arrows renders only the strip too (#155): the press draws the
//! arrow's pressed style, and the release its click. A click where nothing listens for the mouse
//! renders no view at all.

use gpui_kit::{
    Bounds, Modifiers, Pixels, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point,
    px,
};

use super::super::fixture::{Harness, OpenFile, check};
use super::STEPS;
use crate::actions::ToggleAgentFullscreen;

/// More chats than fit into one row of the default dock width.
const CHATS: usize = 24;
/// Clicks on the row's right arrow.
const CLICKS: usize = 3;

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_the_chat_tabs(cx: &mut TestAppContext) {
    let harness = boot_with_chats("scrolling_the_chat_tabs", cx);
    let (row, start) = chat_tab_row(&harness, cx);

    let counts = harness.measure(cx, |cx, window| {
        let mut window_cx = VisualTestContext::from_window(window, cx);
        for _ in 0..STEPS {
            // A plain vertical wheel over the row scrolls it sideways.
            window_cx.simulate_event(ScrollEvent {
                position: row.center(),
                delta: ScrollDelta::Pixels(point(px(0.0), px(-8.0))),
                modifiers: Modifiers::default(),
                ..ScrollEvent::default()
            });
        }
    });
    let (_, end) = chat_tab_row(&harness, cx);
    assert!(
        end < start,
        "the wheel did not scroll the chat tabs: {counts:?}"
    );
    check("scrolling_the_chat_tabs", &counts);
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn paging_the_chat_tabs(cx: &mut TestAppContext) {
    let harness = boot_with_chats("paging_the_chat_tabs", cx);
    let (_, start) = chat_tab_row(&harness, cx);
    // A refreshed frame draws every view, so the cached strip records the arrow's bounds too.
    let mut window_cx = VisualTestContext::from_window(harness.window, cx);
    window_cx.update(|window, _| window.refresh());
    window_cx.run_until_parked();
    let forward = window_cx.debug_bounds("dock-session-tabs-forward");
    assert!(forward.is_some(), "the chat tab row shows no right arrow");
    let forward = forward.unwrap_or_default();

    let counts = harness.measure(cx, |cx, window| {
        let mut window_cx = VisualTestContext::from_window(window, cx);
        for _ in 0..CLICKS {
            window_cx.simulate_click(forward.center(), Modifiers::default());
        }
    });
    let (_, end) = chat_tab_row(&harness, cx);
    assert!(
        end < start,
        "the arrow did not scroll the chat tabs: {counts:?}"
    );
    check("paging_the_chat_tabs", &counts);
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn clicking_beside_the_chat_tab_arrow(cx: &mut TestAppContext) {
    let harness = boot_with_chats("clicking_beside_the_chat_tab_arrow", cx);
    let (_, start) = chat_tab_row(&harness, cx);
    let mut window_cx = VisualTestContext::from_window(harness.window, cx);
    window_cx.update(|window, _| window.refresh());
    window_cx.run_until_parked();
    let arrow = window_cx.debug_bounds("dock-session-tabs-forward");
    assert!(arrow.is_some(), "the chat tab row shows no right arrow");
    let arrow = arrow.unwrap_or_default();
    // The arrow's slot is as tall as the row; the small button sits in its middle.
    let beside = point(arrow.center().x, arrow.top() + px(1.0));

    let counts = harness.measure(cx, |cx, window| {
        let mut window_cx = VisualTestContext::from_window(window, cx);
        for _ in 0..CLICKS {
            window_cx.simulate_click(beside, Modifiers::default());
        }
    });
    let (_, end) = chat_tab_row(&harness, cx);
    assert_eq!(end, start, "the click hit the arrow: {counts:?}");
    check("clicking_beside_the_chat_tab_arrow", &counts);
}

/// Boots the dock in Compact view with more chats than fit into its tab row.
fn boot_with_chats(scenario: &str, cx: &TestAppContext) -> Harness {
    let harness = Harness::boot_with(
        scenario,
        OpenFile::Main,
        |config| config.agent_chat_tabs_compact = true,
        cx,
    );
    let mut added = false;
    harness.update_workspace(cx, |workspace, _, cx| {
        added = workspace
            .agent_panel
            .update(cx, |panel, cx| panel.add_idle_chats_for_perf(CHATS, cx));
    });
    assert!(added, "the agent dock has no project or provider");
    let (row, _) = chat_tab_row(&harness, cx);
    assert!(row.size.width > px(0.0), "the chat tab row was not drawn");
    harness
}

/// The visible part of the chat tab row and its scroll offset.
fn chat_tab_row(harness: &Harness, cx: &TestAppContext) -> (Bounds<Pixels>, Pixels) {
    harness.read_workspace(cx, |workspace, cx| {
        workspace.agent_panel.read(cx).chat_tab_row_for_perf(cx)
    })
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_the_sidebar_chats(cx: &mut TestAppContext) {
    let harness = boot_with_chats("scrolling_the_sidebar_chats", cx);
    cx.dispatch_action(harness.window, ToggleAgentFullscreen);
    let mut window_cx = VisualTestContext::from_window(harness.window, cx);
    window_cx.update(|window, _| window.refresh());
    window_cx.run_until_parked();
    let list = window_cx.debug_bounds("ai-full-rail-active-list");
    assert!(
        list.is_some(),
        "the fullscreen sidebar shows no active chats"
    );
    let list = list.unwrap_or_default();

    let counts = harness.measure(cx, |cx, window| {
        let mut window_cx = VisualTestContext::from_window(window, cx);
        for _ in 0..STEPS {
            window_cx.simulate_event(ScrollEvent {
                position: list.center(),
                delta: ScrollDelta::Pixels(point(px(0.0), px(-8.0))),
                modifiers: Modifiers::default(),
                ..ScrollEvent::default()
            });
        }
    });
    let scrolled = harness.read_workspace(cx, |workspace, cx| {
        workspace
            .agent_panel
            .read(cx)
            .sidebar_chats_offset_for_perf()
    });
    assert!(
        scrolled > px(0.0),
        "the wheel did not scroll the sidebar chats: {counts:?}"
    );
    check("scrolling_the_sidebar_chats", &counts);
}
