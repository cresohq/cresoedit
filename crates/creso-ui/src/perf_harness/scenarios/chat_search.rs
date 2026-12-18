//! Searching the agent chats (#150) from the fullscreen sidebar: typing renders the field and
//! the result list, never the cached chat timeline beside them. Opening a hit selects the chat
//! at the matching message, and Esc brings the chat list back.

use std::time::Duration;

use gpui_kit::{TestAppContext, VisualTestContext};

use super::super::fixture::{Harness, OpenFile, check};
use crate::actions::ToggleAgentFullscreen;
use crate::agent_panel::ChatSearchTarget;

/// Covers the search's typing pause.
const SEARCH_SETTLE: Duration = Duration::from_millis(400);

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_a_chat_search(cx: &mut TestAppContext) {
    let harness = Harness::boot("typing_a_chat_search", OpenFile::Main, cx);
    let mut added = false;
    harness.update_workspace(cx, |workspace, _, cx| {
        added = workspace.agent_panel.update(cx, |panel, cx| {
            let added = panel.add_idle_chats_for_perf(3, cx);
            panel.add_replies_to_chats_for_perf(30, cx);
            added
        });
    });
    assert!(added, "the agent panel has no project or provider");
    cx.dispatch_action(harness.window, ToggleAgentFullscreen);
    let mut window_cx = VisualTestContext::from_window(harness.window, cx);
    window_cx.update(|window, _| window.refresh());
    window_cx.run_until_parked();
    harness.update_workspace(cx, |workspace, window, cx| {
        let panel = workspace.agent_panel.clone();
        panel.update(cx, |panel, cx| panel.focus_chat_search_for_perf(window, cx));
    });
    cx.run_until_parked();

    let counts = harness.measure(cx, |cx, window| {
        for text in ["n", "u", "m", "b", "e", "r", " ", "2"] {
            cx.simulate_input(window, text);
            cx.run_until_parked();
        }
        cx.executor().advance_clock(SEARCH_SETTLE);
        cx.run_until_parked();
    });
    let (active, hits) = search(&harness, cx);
    assert!(
        active,
        "the results did not replace the chat list: {counts:?}"
    );
    assert_eq!(
        hits,
        [(String::from("Chat number 2"), false, Some(0))],
        "unexpected hits: {counts:?}"
    );
    // The first keystroke after focusing draws the whole window once (`CresoWorkspace`); the
    // search itself must not add timeline renders.
    let timeline = counts.get("TimelineView").copied().unwrap_or_default();
    let window_frames = counts.get("CresoWorkspace").copied().unwrap_or_default();
    assert!(
        timeline <= window_frames,
        "typing a search rendered the timeline: {counts:?}"
    );
    check("typing_a_chat_search", &counts);

    // Typing on runs the search again without touching the timeline.
    let more = harness.measure(cx, |cx, window| {
        cx.simulate_input(window, "x");
        cx.run_until_parked();
        cx.simulate_keystrokes(window, "backspace");
        cx.executor().advance_clock(SEARCH_SETTLE);
        cx.run_until_parked();
    });
    assert_eq!(
        more.get("TimelineView").copied().unwrap_or_default(),
        0,
        "typing on rendered the timeline: {more:?}"
    );
    assert_eq!(
        search(&harness, cx).1.len(),
        1,
        "the search did not run again"
    );

    // Opening the hit selects its chat, scrolled to the match instead of the bottom.
    let chat_id = harness.read_workspace(cx, |workspace, cx| {
        workspace.agent_runtime(cx).and_then(|runtime| {
            runtime
                .sessions
                .iter()
                .find(|session| session.title == "Chat number 2")
                .map(|session| session.chat_id.clone())
        })
    });
    let target = ChatSearchTarget {
        chat_id: chat_id.unwrap_or_default(),
        archived: false,
        message_index: Some(0),
    };
    harness.update_workspace(cx, |workspace, window, cx| {
        crate::agent_panel::open_chat_search_hit(workspace, &target, window, cx);
    });
    cx.run_until_parked();
    let shown = harness.read_workspace(cx, |workspace, cx| {
        workspace.agent_panel.read(cx).active_timeline_for_perf(cx)
    });
    assert_eq!(shown, Some((String::from("Chat number 2"), false)));

    // Esc in the field clears it and brings the chat list back.
    harness.update_workspace(cx, |workspace, window, cx| {
        let panel = workspace.agent_panel.clone();
        panel.update(cx, |panel, cx| panel.focus_chat_search_for_perf(window, cx));
    });
    cx.run_until_parked();
    cx.simulate_keystrokes(harness.window, "escape");
    cx.run_until_parked();
    let text = harness.read_workspace(cx, |workspace, cx| {
        workspace.agent_panel.read(cx).chat_search_text_for_perf(cx)
    });
    let (active, hits) = search(&harness, cx);
    assert!(
        text.is_empty() && !active && hits.is_empty(),
        "Esc left the search open: {text:?}"
    );
}

/// A search typed while the project's chats are still loading (#337) shows them once the load
/// is done, without typing again. Checks results only, so it has no baseline entry.
#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn chat_search_waits_for_loading_chats(cx: &mut TestAppContext) {
    let harness = Harness::boot("chat_search_waits_for_loading_chats", OpenFile::Main, cx);
    let mut loading = Vec::new();
    harness.update_workspace(cx, |workspace, _, cx| {
        loading = workspace.agent_panel.update(cx, |panel, cx| {
            panel.add_idle_chats_for_perf(3, cx);
            panel.add_replies_to_chats_for_perf(1, cx);
            panel.start_loading_chats_for_perf(cx)
        });
    });
    assert_eq!(
        loading.len(),
        3,
        "the agent panel has no project or provider"
    );
    cx.dispatch_action(harness.window, ToggleAgentFullscreen);
    cx.run_until_parked();
    harness.update_workspace(cx, |workspace, window, cx| {
        let panel = workspace.agent_panel.clone();
        panel.update(cx, |panel, cx| panel.focus_chat_search_for_perf(window, cx));
    });
    cx.run_until_parked();
    cx.simulate_input(harness.window, "number 1");
    cx.executor().advance_clock(SEARCH_SETTLE);
    cx.run_until_parked();
    let (active, hits) = search(&harness, cx);
    assert!(
        active && hits.is_empty(),
        "searched a loading store: {hits:?}"
    );

    let mut finished = false;
    harness.update_workspace(cx, |workspace, _, cx| {
        finished = workspace.agent_panel.update(cx, |panel, cx| {
            panel.finish_loading_chats_for_perf(std::mem::take(&mut loading), cx)
        });
    });
    assert!(finished, "no agent host to report the load");
    cx.run_until_parked();
    cx.executor().advance_clock(SEARCH_SETTLE);
    cx.run_until_parked();
    assert_eq!(
        search(&harness, cx).1,
        [(String::from("Chat number 1"), false, Some(0))],
        "the loaded chats were not searched"
    );
}

fn search(harness: &Harness, cx: &TestAppContext) -> (bool, Vec<(String, bool, Option<usize>)>) {
    harness.read_workspace(cx, |workspace, cx| {
        workspace.agent_panel.read(cx).chat_search_for_perf(cx)
    })
}
