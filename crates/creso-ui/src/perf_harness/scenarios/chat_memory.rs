//! What a scrolled chat was drawn from is given back when the chat is archived, and with one
//! frame a few seconds after the last scroll. Checks state, not render counts.

use std::time::Duration;

use gpui_kit::{TestAppContext, VisualTestContext, point};

use super::super::fixture::{Harness, OpenFile, swipe};
use crate::actions::ToggleAgentFullscreen;

/// Longer than a window waits after the last scroll.
const IDLE: Duration = Duration::from_secs(4);

/// Opens a chat with long replies in the AI workspace and scrolls up through a part of it.
fn boot_and_scroll(scenario: &str, cx: &mut TestAppContext) -> (Harness, VisualTestContext) {
    let harness = Harness::boot(scenario, OpenFile::Main, cx);
    let mut added = false;
    harness.update_workspace(cx, |workspace, _, cx| {
        added = workspace.agent_panel.update(cx, |panel, cx| {
            let added = panel.add_idle_chats_for_perf(2, cx);
            panel.add_replies_to_chats_for_perf(40, cx);
            added
        });
    });
    assert!(added, "the agent panel has no project or provider");
    cx.dispatch_action(harness.window, ToggleAgentFullscreen);
    let mut window = VisualTestContext::from_window(harness.window, cx);
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let size = window.update(|window, _| window.viewport_size());
    for _ in 0..6 {
        let middle = point(size.width * 0.6, size.height * 0.5);
        window.simulate_event(swipe(middle, -30.0));
        window.run_until_parked();
    }
    let (held, _) = state(&mut window);
    assert_eq!(held, 1, "the chat scrolls with a layer");
    (harness, window)
}

/// How many scroll layers hold content, and how many frames the window has drawn.
fn state(window: &mut VisualTestContext) -> (usize, u64) {
    window.update(|window, _| (window.held_scroll_layers(), window.drawn_frames()))
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn archiving_a_scrolled_chat_drops_its_scroll_layer(cx: &mut TestAppContext) {
    let (harness, mut window) = boot_and_scroll("archiving_a_scrolled_chat", cx);
    harness.update_workspace(cx, |workspace, _, cx| {
        let shown = workspace.active_agent_session_id(cx);
        assert!(shown.is_some(), "no chat is shown");
        workspace.archive_agent_session(shown.unwrap_or_default(), cx);
    });
    window.run_until_parked();
    // The clock did not advance, so this is not the drop of an idle window.
    assert_eq!(state(&mut window).0, 0, "the archived chat kept its layer");
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_scrolled_chat_drops_its_scroll_layer_when_idle(cx: &mut TestAppContext) {
    let (_harness, mut window) = boot_and_scroll("a_scrolled_chat_when_idle", cx);
    // What else the app draws while time passes (a tip, a check of the disk) is not the point:
    // the frames after the drop show that nothing keeps running.
    window.executor().advance_clock(IDLE);
    window.run_until_parked();
    assert_eq!(state(&mut window).0, 0, "the idle window kept the layer");
}
