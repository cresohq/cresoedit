//! Shortcuts keep working after the element holding the focus is hidden (#94).
//!
//! These replay the steps in a real workspace window and check where the focus lands; they do
//! not count renders, so they have no baseline entry.

use creso_kit::{Focusable, TestAppContext};

use super::super::fixture::{Harness, OpenFile};
use crate::actions::{ToggleProjectManager, ToggleSidebar};
use crate::workspace::CresoWorkspace;

/// Whether the active editor holds the focus.
fn editor_focused(harness: &Harness, cx: &TestAppContext) -> bool {
    harness.read_window(cx, |workspace, window, cx| {
        workspace
            .active_focused_doc_id()
            .and_then(|id| workspace.editors.get(&id))
            .is_some_and(|slot| slot.state.read(cx).focus_handle(cx).is_focused(window))
    })
}

/// Whether a drawn element holds the focus, so keys reach the workspace's shortcuts.
fn focus_is_drawn(harness: &Harness, cx: &TestAppContext) -> bool {
    harness.read_window(cx, |workspace, window, cx| {
        workspace.focus_handle(cx).contains_focused(window, cx)
    })
}

fn sidebar_visible(harness: &Harness, cx: &TestAppContext) -> bool {
    harness.read_workspace(cx, |workspace, _| workspace.config.sidebar_visible)
}

fn sidebar_has_focus(harness: &Harness, cx: &TestAppContext) -> bool {
    harness.read_window(cx, |_, window, _| CresoWorkspace::sidebar_has_focus(window))
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn hiding_the_focused_sidebar_focuses_the_editor(cx: &mut TestAppContext) {
    let harness = Harness::boot("hiding_the_focused_sidebar", OpenFile::Main, cx);
    cx.dispatch_action(harness.window, ToggleProjectManager);
    cx.run_until_parked();
    assert!(
        sidebar_has_focus(&harness, cx),
        "the project filter did not take the focus"
    );

    cx.simulate_keystrokes(harness.window, "secondary-b");
    cx.run_until_parked();
    assert!(!sidebar_visible(&harness, cx), "the sidebar did not hide");
    assert!(
        editor_focused(&harness, cx),
        "the editor did not get the focus"
    );

    // The next shortcut works without a click.
    cx.simulate_keystrokes(harness.window, "secondary-b");
    cx.run_until_parked();
    assert!(
        sidebar_visible(&harness, cx),
        "the shortcut after hiding did nothing"
    );
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn hiding_the_sidebar_keeps_the_focus_outside_it(cx: &mut TestAppContext) {
    let harness = Harness::boot("hiding_the_unfocused_sidebar", OpenFile::Main, cx);
    // Focus the workspace root, which stays drawn when the sidebar hides.
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.focus_handle(cx).focus(window, cx);
    });
    cx.dispatch_action(harness.window, ToggleSidebar);
    cx.run_until_parked();
    assert!(!sidebar_visible(&harness, cx), "the sidebar did not hide");
    assert!(
        !editor_focused(&harness, cx),
        "hiding a sidebar without the focus moved it to the editor"
    );
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_removed_focused_element_hands_the_focus_to_the_workspace(cx: &mut TestAppContext) {
    let harness = Harness::boot("removed_focused_element", OpenFile::Main, cx);
    cx.dispatch_action(harness.window, ToggleProjectManager);
    cx.run_until_parked();
    assert!(
        sidebar_has_focus(&harness, cx),
        "the project filter did not take the focus"
    );

    // Hide the sidebar without going through `toggle_sidebar`, like a future panel might.
    harness.update_workspace(cx, |workspace, _, cx| {
        workspace.config.sidebar_visible = false;
        cx.notify();
    });
    assert!(
        focus_is_drawn(&harness, cx),
        "the focus stayed on a removed element"
    );

    cx.simulate_keystrokes(harness.window, "secondary-b");
    cx.run_until_parked();
    assert!(
        sidebar_visible(&harness, cx),
        "the shortcut after the focus loss did nothing"
    );
}
