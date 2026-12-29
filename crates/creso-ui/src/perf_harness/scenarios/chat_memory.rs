//! What a scrolled chat was drawn from is given back when the chat is archived, and with one
//! frame a few seconds after the last scroll; the Markdown of long replies already while reading.

use std::time::Duration;

use creso_chats_client::copy::ChatKey;
use creso_kit::component::text::TextViewState;
use creso_kit::{Context, TestAppContext, VisualTestContext, WeakEntity, point};

#[cfg(target_os = "linux")]
use super::super::fixture::check;
use super::super::fixture::{Harness, OpenFile, swipe};
use crate::actions::ToggleAgentFullscreen;
use creso_ui_chat::AgentPanelView;

/// Longer than a window waits after the last scroll.
const IDLE: Duration = Duration::from_secs(4);

/// Opens a chat with the replies `fill` adds in the AI workspace.
fn boot(
    scenario: &str,
    cx: &mut TestAppContext,
    fill: impl FnOnce(&AgentPanelView, &mut Context<'_, AgentPanelView>),
) -> (Harness, VisualTestContext) {
    let harness = Harness::boot(scenario, OpenFile::Main, cx);
    let mut added = false;
    harness.update_workspace(cx, |workspace, _, cx| {
        added = workspace.agent_panel.update(cx, |panel, cx| {
            let added = panel.add_idle_chats_for_perf(2, cx);
            fill(panel, cx);
            added
        });
    });
    assert!(added, "the agent panel has no project or provider");
    cx.dispatch_action(harness.window, ToggleAgentFullscreen);
    let mut window = VisualTestContext::from_window(harness.window, cx);
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    (harness, window)
}

fn scroll_up(steps: usize, distance: f32, window: &mut VisualTestContext) {
    let size = window.update(|window, _| window.viewport_size());
    let middle = point(size.width * 0.6, size.height * 0.5);
    for _ in 0..steps {
        window.simulate_event(swipe(middle, -distance));
        window.run_until_parked();
    }
}

/// Opens a chat with long replies in the AI workspace and scrolls up through a part of it.
fn boot_and_scroll(scenario: &str, cx: &mut TestAppContext) -> (Harness, VisualTestContext) {
    let (harness, mut window) = boot(scenario, cx, |panel, cx| {
        panel.add_replies_to_chats_for_perf(40, cx);
    });
    scroll_up(6, 30.0, &mut window);
    let (held, _) = state(&mut window);
    assert_eq!(held, 1, "the chat scrolls with a layer");
    (harness, window)
}

/// How many scroll layers hold content, and how many frames the window has drawn.
fn state(window: &mut VisualTestContext) -> (usize, u64) {
    window.update(|window, _| (window.held_scroll_layers(), window.drawn_frames()))
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn archiving_a_scrolled_chat_drops_its_scroll_layer(cx: &mut TestAppContext) {
    let (harness, mut window) = boot_and_scroll("archiving_a_scrolled_chat", cx);
    harness.update_workspace(cx, |workspace, _, cx| {
        let shown = workspace.chat().active_agent_session_id(cx);
        assert!(shown.is_some(), "no chat is shown");
        workspace.with_chat(cx, |chat, cx| {
            chat.archive_agent_session(shown.unwrap_or(ChatKey::PREVIEW), cx);
        });
    });
    window.run_until_parked();
    // The clock did not advance, so this is not the drop of an idle window.
    assert_eq!(state(&mut window).0, 0, "the archived chat kept its layer");
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_scrolled_chat_drops_its_scroll_layer_when_idle(cx: &mut TestAppContext) {
    let (_harness, mut window) = boot_and_scroll("a_scrolled_chat_when_idle", cx);
    // What else the app draws while time passes (a tip, a check of the disk) is not the point:
    // the frames after the drop show that nothing keeps running.
    window.executor().advance_clock(IDLE);
    window.run_until_parked();
    assert_eq!(state(&mut window).0, 0, "the idle window kept the layer");
}

/// The Markdown the shown chat holds.
fn held_markdown(harness: &Harness, cx: &VisualTestContext) -> Vec<WeakEntity<TextViewState>> {
    harness.read_workspace(cx, |workspace, cx| {
        workspace.agent_panel.read(cx).held_markdown_for_perf(cx)
    })
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_long_chat_holds_few_messages_and_none_once_archived(cx: &mut TestAppContext) {
    const REPLIES: usize = 30;
    let (harness, mut window) = boot("archiving_a_long_chat", cx, |panel, cx| {
        panel.add_long_replies_for_perf(REPLIES, cx);
    });
    let mut seen = held_markdown(&harness, &window);
    for _ in 0..50 {
        scroll_up(4, 800.0, &mut window);
        let held = held_markdown(&harness, &window);
        assert!((1..=8).contains(&held.len()), "{} are held", held.len());
        seen.extend(held);
    }
    let messages = |seen: &[WeakEntity<TextViewState>]| {
        let mut ids: Vec<_> = seen.iter().map(|state| state.entity_id()).collect();
        ids.sort_unstable();
        ids.dedup();
        ids.len()
    };
    assert!(messages(&seen) > 12, "the scroll went over many replies");

    // Both chats, so no other one takes the place of the last.
    for _ in 0..2 {
        harness.update_workspace(cx, |workspace, _, cx| {
            let shown = workspace.chat().active_agent_session_id(cx);
            assert!(shown.is_some(), "no chat is shown");
            workspace.with_chat(cx, |chat, cx| {
                chat.archive_agent_session(shown.unwrap_or(ChatKey::PREVIEW), cx);
            });
        });
        window.run_until_parked();
        seen.extend(held_markdown(&harness, &window));
    }
    let left = seen.iter().filter(|state| state.upgrade().is_some());
    assert_eq!(left.count(), 0, "archived messages are still in memory");
}

/// Reads up through long replies and back down over those the timeline dropped.
// Not recorded in `perf-baseline.json` (macOS) yet: record it there with
// `./scripts/perf-check.sh --update`, then drop this `cfg`.
#[cfg(target_os = "linux")]
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_long_replies(cx: &mut TestAppContext) {
    let (harness, _) = boot("scrolling_long_replies", cx, |panel, cx| {
        panel.add_long_replies_for_perf(20, cx);
    });
    let counts = harness.measure(cx, |cx, window| {
        let mut window = VisualTestContext::from_window(window, cx);
        scroll_up(100, 150.0, &mut window);
        scroll_up(100, -150.0, &mut window);
    });
    check("scrolling_long_replies", &counts);
}
