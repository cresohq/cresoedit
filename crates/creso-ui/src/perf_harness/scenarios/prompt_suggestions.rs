//! Next-message suggestions in the agent composer: Tab and mouse click take over the complete
//! plain text, typing hides the suggestion and clearing brings it back, and typing causes no
//! extra renders compared to having the feature off.

use creso_kit::{Modifiers, TestAppContext, VisualTestContext};

use super::super::fixture::{Harness, OpenFile};

const HINT: &str = "agent-prompt-suggestion-tab";

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn tab_takes_over_full_multiline_suggestion_and_clearing_restores_it(cx: &mut TestAppContext) {
    let full = "write step 2 as code\nand add unit tests for edge cases";
    let harness = boot_with_suggestion("prompt_suggestion_tab", true, full, cx);
    assert!(is_shown(&harness, HINT, cx), "Tab hint should be shown");
    assert_eq!(
        placeholder(&harness, cx),
        "write step 2 as code and add unit tests for edge cases"
    );

    // Focus the composer and press Tab: inserts complete multi-line text, does not auto-send.
    focus_composer(&harness, cx);
    cx.simulate_keystrokes(harness.window, "tab");
    cx.run_until_parked();
    assert_eq!(draft(&harness, cx), full);
    assert!(!is_shown(&harness, HINT, cx), "hint should hide after Tab");

    // Emptying the box without sending restores the suggestion.
    harness.update_workspace(cx, |ws, window, cx| {
        ws.chat()
            .agent_state(cx)
            .prompt_input
            .clone()
            .update(cx, |input, cx| input.set_value("", window, cx));
    });
    cx.run_until_parked();
    assert!(
        is_shown(&harness, HINT, cx),
        "hint should return when emptied"
    );
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn clicking_hint_takes_over_suggestion(cx: &TestAppContext) {
    let harness = boot_with_suggestion("prompt_suggestion_click", true, "run cargo test", cx);
    click(&harness, HINT, cx);
    assert_eq!(draft(&harness, cx), "run cargo test");
    assert!(!is_shown(&harness, HINT, cx));
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn setting_off_shows_no_suggestion_and_tab_behaves_normally(cx: &mut TestAppContext) {
    let harness = boot_with_suggestion("prompt_suggestion_off", false, "run cargo test", cx);
    assert!(
        !is_shown(&harness, HINT, cx),
        "hint must not show when setting is off"
    );
    focus_composer(&harness, cx);
    cx.simulate_keystrokes(harness.window, "tab");
    cx.run_until_parked();
    assert_ne!(draft(&harness, cx), "run cargo test");

    // Turning the setting on in Settings -> Agents enables the suggestion immediately.
    harness.update_workspace(cx, |ws, window, cx| {
        ws.open_settings_modal(window, cx);
        ws.set_settings_category(crate::settings_modal::SettingsCategory::Agents, window, cx);
    });
    cx.run_until_parked();
    click(&harness, "switch-Suggest the next message", cx);
    assert!(
        harness.read_workspace(cx, |ws, _| ws.config.agent_prompt_suggestions),
        "clicking the Settings toggle should enable agent_prompt_suggestions"
    );
    harness.update_workspace(cx, crate::workspace::CresoWorkspace::dismiss_modal);
    cx.run_until_parked();
    assert!(
        is_shown(&harness, HINT, cx),
        "hint should appear immediately after enabling the setting"
    );
    assert_eq!(placeholder(&harness, cx), "run cargo test");
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_with_a_suggestion_adds_no_extra_renders(cx: &mut TestAppContext) {
    let harness =
        boot_with_suggestion("prompt_suggestion_typing", true, "write step 2 as code", cx);
    focus_composer(&harness, cx);
    let counts = harness.measure(cx, |cx, window| {
        for _ in 0..20 {
            cx.simulate_input(window, "a");
            cx.run_until_parked();
        }
    });
    assert_eq!(draft(&harness, cx), "a".repeat(20));
    assert!(!is_shown(&harness, HINT, cx));
    assert_eq!(
        counts.get("AgentPanelView").copied().unwrap_or(0),
        21,
        "typing 20 chars should render AgentPanelView once for the initial frame plus once per keystroke: {counts:?}"
    );
    assert_eq!(
        counts.get("TimelineView").copied().unwrap_or(0),
        1,
        "hiding the suggestion on char 1 must not rebuild the cached timeline: {counts:?}"
    );
    assert_eq!(
        counts.get("ChatTabStripView").copied().unwrap_or(0),
        1,
        "hiding the suggestion on char 1 must not rebuild the cached tab strip: {counts:?}"
    );
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn deleted_inline_attachment_and_language_switch_keep_suggestion_working(cx: &mut TestAppContext) {
    let harness = boot_with_suggestion("prompt_suggestion_edge", true, "write tests next", cx);
    // Insert a real inline attachment token, then clear the input without sending so the stale
    // `inline_attachments` map entry remains while the composer is empty again.
    harness.update_workspace(cx, |ws, window, cx| {
        ws.with_chat(cx, |chat, cx| {
            chat.attach_active_editor_context_to_agent(window, cx);
        });
    });
    cx.run_until_parked();
    assert!(
        !is_shown(&harness, HINT, cx),
        "hint must hide while an inline attachment token is in the composer"
    );
    harness.update_workspace(cx, |ws, window, cx| {
        ws.chat()
            .agent_state(cx)
            .prompt_input
            .clone()
            .update(cx, |input, cx| input.set_value("", window, cx));
    });
    cx.run_until_parked();
    assert!(
        is_shown(&harness, HINT, cx),
        "deleting the inline attachment token must restore the Tab hint"
    );

    // Switching interface language calls refresh_placeholders; the active suggestion stays shown.
    cx.update(|cx| crate::interface_language::apply("zh-CN", cx));
    cx.run_until_parked();
    assert!(is_shown(&harness, HINT, cx));
    assert_eq!(placeholder(&harness, cx), "write tests next");
    cx.update(|cx| crate::interface_language::apply("en", cx));
    cx.run_until_parked();
    assert_eq!(placeholder(&harness, cx), "write tests next");

    focus_composer(&harness, cx);
    cx.simulate_keystrokes(harness.window, "tab");
    cx.run_until_parked();
    assert_eq!(draft(&harness, cx), "write tests next");
}

fn boot_with_suggestion(
    scenario: &str,
    enabled: bool,
    suggestion: &str,
    cx: &TestAppContext,
) -> Harness {
    let harness = Harness::boot_with(
        scenario,
        OpenFile::Main,
        move |config| {
            config.agent_dock_visible = true;
            config.agent_prompt_suggestions = enabled;
        },
        cx,
    );
    harness.update_workspace(cx, |ws, _, cx| {
        ws.agent_panel.update(cx, |panel, cx| {
            panel.add_idle_chats_for_perf(1, cx);
            panel.set_prompt_suggestion_for_perf(None, Some(suggestion), cx);
        });
    });
    cx.run_until_parked();
    let mut window = VisualTestContext::from_window(harness.window, cx);
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    harness
}

fn focus_composer(harness: &Harness, cx: &TestAppContext) {
    harness.update_workspace(cx, |ws, window, cx| {
        ws.with_chat(cx, |chat, cx| chat.focus_agent_prompt_input(window, cx));
    });
    cx.run_until_parked();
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

fn placeholder(harness: &Harness, cx: &TestAppContext) -> String {
    harness.read_workspace(cx, |ws, cx| {
        ws.chat()
            .agent_state(cx)
            .prompt_input
            .read(cx)
            .presentation()
            .placeholder()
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
