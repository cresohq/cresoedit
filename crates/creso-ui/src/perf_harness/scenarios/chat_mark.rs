//! Marking a chat from the context menu of its tab: only that chat is marked, and no tab changes
//! its size or place.

use creso_kit::{Bounds, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext};

use super::super::fixture::{Harness, OpenFile};
use crate::actions::ToggleAgentChatMark;

/// The chat that is right-clicked; not the active one, which is the first.
const TARGET: usize = 1;

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn marking_a_chat_from_its_tab(cx: &mut TestAppContext) {
    let harness = Harness::boot("marking_a_chat_from_its_tab", OpenFile::Main, cx);
    harness.update_workspace(cx, |ws, _, cx| {
        ws.agent_panel
            .update(cx, |panel, cx| panel.add_idle_chats_for_perf(3, cx));
    });
    assert_eq!(marks(&harness, cx), [false; 3]);

    toggle_mark(&harness, cx);
    let before = tabs(&harness, cx);
    assert_eq!(marks(&harness, cx), [false, true, false]);

    toggle_mark(&harness, cx);
    assert_eq!(marks(&harness, cx), [false; 3]);
    assert_eq!(
        tabs(&harness, cx),
        before,
        "the mark moved or resized a tab"
    );
}

fn toggle_mark(harness: &Harness, cx: &mut TestAppContext) {
    let target = tabs(harness, cx).get(TARGET).copied();
    assert!(target.is_some(), "the chat has no tab");
    let mut window = VisualTestContext::from_window(harness.window, cx);
    window.simulate_mouse_down(
        target.unwrap_or_default().center(),
        MouseButton::Right,
        Modifiers::default(),
    );
    window.run_until_parked();
    cx.dispatch_action(harness.window, ToggleAgentChatMark);
    cx.run_until_parked();
}

fn marks(harness: &Harness, cx: &TestAppContext) -> Vec<bool> {
    harness.read_workspace(cx, |ws, cx| ws.agent_panel.read(cx).chat_marks_for_perf(cx))
}

fn tabs(harness: &Harness, cx: &TestAppContext) -> Vec<Bounds<Pixels>> {
    let mut window = VisualTestContext::from_window(harness.window, cx);
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    harness.read_workspace(cx, |ws, cx| {
        ws.agent_panel.read(cx).chat_tabs_for_perf(cx).0
    })
}
