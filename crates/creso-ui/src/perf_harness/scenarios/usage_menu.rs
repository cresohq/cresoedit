//! The composer's usage button: a click lists all limits, Escape or a click elsewhere closes the
//! list again, and a press on the refresh button next to it leaves it open.

use creso_agents::UsageWindow;
use creso_kit::{Modifiers, MouseButton, TestAppContext, VisualTestContext};
use creso_ui_agents::editor::AppChats as _;

use super::super::fixture::{Harness, OpenFile};
use crate::agent_registry::AgentRegistry;

const BUTTON: &str = "agent-usage-button";
const MENU: &str = "agent-usage-menu";
const REFRESH: &str = "agent-usage-refresh";

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_click_lists_the_limits_and_escape_closes_them(cx: &TestAppContext) {
    let harness = Harness::boot("usage_menu", OpenFile::Main, cx);
    harness.update_workspace(cx, |ws, window, cx| {
        ws.agent_panel
            .update(cx, |panel, cx| panel.add_idle_chats_for_perf(1, cx));
        let cwd = ws.chat().bound_agent_cwd(cx);
        let chat = ws.chat().active_agent_session_id(cx);
        assert!(chat.is_some(), "no chat is open");
        AgentRegistry::with_session_mut(
            &cwd,
            chat.unwrap_or_default(),
            false,
            &mut cx.chats(),
            |session| {
                session.usage.quota_windows = vec![UsageWindow {
                    label: String::from("5h Window"),
                    used_percent: 62.0,
                    reset_at: None,
                }];
            },
        );
        ws.with_chat(cx, |chat, cx| chat.focus_agent_prompt_input(window, cx));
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

    // Only the press: the release would read the limits from the network.
    assert!(
        is_shown(&mut window, REFRESH),
        "the refresh button is missing"
    );
    let refresh = window.debug_bounds(REFRESH).unwrap_or_default();
    window.simulate_mouse_down(refresh.center(), MouseButton::Left, Modifiers::default());
    assert!(
        is_shown(&mut window, MENU),
        "the refresh button closed the list"
    );

    // A press anywhere else still closes it.
    window.simulate_mouse_down(
        menu.bottom_right() + creso_kit::point(creso_kit::px(40.), creso_kit::px(-4.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert!(
        !is_shown(&mut window, MENU),
        "a press outside left the list open"
    );
    window.simulate_click(button.center(), Modifiers::default());
    assert!(
        is_shown(&mut window, MENU),
        "the second click opened no list"
    );

    window.simulate_keystrokes("escape");
    assert!(!is_shown(&mut window, MENU), "Escape left the list open");

    // Focus is back in the message field, so typing goes on right away.
    window.simulate_input("h");
    window.run_until_parked();
    let draft = harness.read_workspace(cx, |ws, cx| {
        ws.chat()
            .agent_state(cx)
            .prompt_input
            .read(cx)
            .value()
            .to_string()
    });
    assert_eq!(draft, "h");
}

fn is_shown(window: &mut VisualTestContext, selector: &'static str) -> bool {
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    window.debug_bounds(selector).is_some()
}
