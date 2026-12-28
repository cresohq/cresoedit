//! The tip in a new chat: a click fills the message field, writing something removes it, and ×
//! turns tips off.

use creso_agents::ProviderId;
use creso_kit::{Modifiers, TestAppContext, VisualTestContext};

use super::super::fixture::{Harness, OpenFile};
use crate::agent_panel::show_chat_tip;

const TIP: &str = "agent-chat-tip";

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_click_on_the_tip_fills_the_message_field(cx: &TestAppContext) {
    let harness = boot_with_tip("a_click_on_the_tip", cx);
    click(&harness, TIP, cx);
    let draft = draft(&harness, cx);
    assert!(draft.contains("CresoEdit theme"), "draft: {draft:?}");
    assert!(!is_shown(&harness, TIP, cx), "the used tip stayed");

    // Today's tip is used up, so the next chat shows none.
    show_tip(&harness, cx);
    assert!(!is_shown(&harness, TIP, cx), "a second tip on one day");
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn writing_a_message_removes_the_tip(cx: &mut TestAppContext) {
    let harness = boot_with_tip("writing_removes_the_tip", cx);
    harness.update_workspace(cx, |ws, window, cx| {
        ws.with_chat(cx, |chat, cx| chat.focus_agent_prompt_input(window, cx));
    });
    cx.simulate_input(harness.window, "h");
    cx.run_until_parked();
    assert_eq!(draft(&harness, cx), "h");
    assert!(!is_shown(&harness, TIP, cx), "the tip stayed");
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_close_button_turns_tips_off(cx: &TestAppContext) {
    let harness = boot_with_tip("the_close_button_turns_tips_off", cx);
    click(&harness, "agent-chat-tip-off", cx);
    assert!(!is_shown(&harness, TIP, cx), "the tip stayed");
    assert!(harness.read_workspace(cx, |ws, _| !ws.config.agent_chat_tips));
    assert_eq!(draft(&harness, cx), "");
}

fn boot_with_tip(scenario: &str, cx: &TestAppContext) -> Harness {
    let harness = Harness::boot(scenario, OpenFile::Main, cx);
    harness.update_workspace(cx, |ws, _, cx| {
        ws.agent_panel
            .update(cx, |panel, cx| panel.add_idle_chats_for_perf(1, cx));
    });
    show_tip(&harness, cx);
    assert!(is_shown(&harness, TIP, cx), "the new chat shows no tip");
    harness
}

fn show_tip(harness: &Harness, cx: &TestAppContext) {
    harness.update_workspace(cx, |ws, _, cx| {
        let chat = ws.chat().agent_state(cx).active_chat_id.clone();
        assert!(chat.is_some(), "no chat is open");
        ws.with_chat(cx, |ws, cx| {
            show_chat_tip(ws, chat.unwrap_or_default(), ProviderId::Claude, None, cx);
        });
    });
}

fn draft(harness: &Harness, cx: &TestAppContext) -> String {
    harness.read_workspace(cx, |ws, cx| {
        ws.chat()
            .agent_state(cx)
            .prompt_input
            .read(cx)
            .value()
            .to_string()
    })
}

fn is_shown(harness: &Harness, selector: &'static str, cx: &TestAppContext) -> bool {
    let mut window = VisualTestContext::from_window(harness.window, cx);
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    window.debug_bounds(selector).is_some()
}

fn click(harness: &Harness, selector: &'static str, cx: &TestAppContext) {
    let mut window = VisualTestContext::from_window(harness.window, cx);
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let bounds = window.debug_bounds(selector);
    assert!(bounds.is_some(), "{selector} is not shown");
    window.simulate_click(bounds.unwrap_or_default().center(), Modifiers::default());
    window.run_until_parked();
}
