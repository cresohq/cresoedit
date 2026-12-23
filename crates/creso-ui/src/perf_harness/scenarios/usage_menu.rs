//! The composer's usage button: a click lists all limits, Escape closes the list again.

use creso_agents::UsageWindow;
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext};

use super::super::fixture::{Harness, OpenFile};
use crate::agent_registry::AgentRegistry;

const BUTTON: &str = "agent-usage-button";
const MENU: &str = "agent-usage-menu";

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_click_lists_the_limits_and_escape_closes_them(cx: &TestAppContext) {
    let harness = Harness::boot("usage_menu", OpenFile::Main, cx);
    harness.update_workspace(cx, |ws, window, cx| {
        ws.agent_panel
            .update(cx, |panel, cx| panel.add_idle_chats_for_perf(1, cx));
        let cwd = ws.bound_agent_cwd(cx);
        let chat = ws.active_agent_session_id(cx);
        assert!(chat.is_some(), "no chat is open");
        AgentRegistry::with_session_mut(&cwd, chat.unwrap_or_default(), false, cx, |session| {
            session.usage.quota_windows = vec![UsageWindow {
                label: String::from("5h Window"),
                used_percent: 62.0,
                reset_at: None,
            }];
        });
        ws.focus_agent_prompt_input(window, cx);
        cx.notify();
    });

    let mut window = VisualTestContext::from_window(harness.window, cx);
    assert!(!is_shown(&mut window, MENU), "the list is open at first");
    assert!(is_shown(&mut window, BUTTON), "the usage button is missing");
    let button = window.debug_bounds(BUTTON).unwrap_or_default();
    window.simulate_click(button.center(), Modifiers::default());
    assert!(is_shown(&mut window, MENU), "the click opened no list");
    let menu = window.debug_bounds(MENU).unwrap_or_default();
    assert!(menu.bottom() <= button.top(), "the list covers its button");

    window.simulate_keystrokes("escape");
    assert!(!is_shown(&mut window, MENU), "Escape left the list open");

    // Focus is back in the message field, so typing goes on right away.
    window.simulate_input("h");
    window.run_until_parked();
    let draft = harness.read_workspace(cx, |ws, cx| {
        ws.agent_state(cx).prompt_input.read(cx).value().to_string()
    });
    assert_eq!(draft, "h");
}

fn is_shown(window: &mut VisualTestContext, selector: &'static str) -> bool {
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    window.debug_bounds(selector).is_some()
}
