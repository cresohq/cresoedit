//! Scrolling the agent dock's Compact chat tab row renders only the strip (#115).

use gpui_kit::{Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px};

use super::super::fixture::{Harness, OpenFile, check};
use super::STEPS;

/// More chats than fit into one row of the default dock width.
const CHATS: usize = 24;

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_the_chat_tabs(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "scrolling_the_chat_tabs",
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
    let (row, start) = harness.read_workspace(cx, |workspace, cx| {
        workspace.agent_panel.read(cx).chat_tab_row_for_perf(cx)
    });
    assert!(row.size.width > px(0.0), "the chat tab row was not drawn");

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
    let (_, end) = harness.read_workspace(cx, |workspace, cx| {
        workspace.agent_panel.read(cx).chat_tab_row_for_perf(cx)
    });
    assert!(
        end < start,
        "the wheel did not scroll the chat tabs: {counts:?}"
    );
    check("scrolling_the_chat_tabs", &counts);
}
