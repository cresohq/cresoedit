//! Render-count scenarios. Each replays one everyday interaction and checks the renders it causes.
//!
//! Scenario names are keys in `perf-baseline.json`; renaming one needs a baseline update.

use gpui_kit::{Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px};

use super::fixture::{Harness, OpenFile, check};
use crate::actions::{ToggleGitPanel, ToggleOutlinePanel, ToggleSplitEditor};

/// Keystrokes or scroll steps per scenario.
const STEPS: usize = 50;

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_single_pane(cx: &mut TestAppContext) {
    let harness = Harness::boot("typing_single_pane", OpenFile::Main, cx);
    let counts = harness.measure(cx, type_characters);
    assert!(harness.focused_text(cx).starts_with(&"a".repeat(STEPS)));
    check("typing_single_pane", &counts);
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_split_panes(cx: &mut TestAppContext) {
    let harness = Harness::boot("typing_split_panes", OpenFile::MainAndLong, cx);
    cx.dispatch_action(harness.window, ToggleSplitEditor);
    let panes = harness.read_workspace(cx, |workspace, _| workspace.layout.pane_count());
    assert_eq!(panes, 2, "the split did not open");
    let counts = harness.measure(cx, type_characters);
    assert!(harness.focused_text(cx).starts_with(&"a".repeat(STEPS)));
    check("typing_split_panes", &counts);
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_with_git_sidebar(cx: &mut TestAppContext) {
    let harness = Harness::boot("typing_with_git_sidebar", OpenFile::Main, cx);
    cx.dispatch_action(harness.window, ToggleGitPanel);
    harness.focus_editor(cx);
    let counts = harness.measure(cx, type_characters);
    assert!(harness.focused_text(cx).starts_with(&"a".repeat(STEPS)));
    check("typing_with_git_sidebar", &counts);
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_with_outline_sidebar(cx: &mut TestAppContext) {
    let harness = Harness::boot("typing_with_outline_sidebar", OpenFile::Main, cx);
    cx.dispatch_action(harness.window, ToggleOutlinePanel);
    harness.focus_editor(cx);
    let counts = harness.measure(cx, type_characters);
    assert!(harness.focused_text(cx).starts_with(&"a".repeat(STEPS)));
    check("typing_with_outline_sidebar", &counts);
}

/// Each step moves the cursor into the next function, so the Outline's highlight moves each time.
#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn moving_the_cursor_with_outline(cx: &mut TestAppContext) {
    let harness = Harness::boot("moving_the_cursor_with_outline", OpenFile::Long, cx);
    cx.dispatch_action(harness.window, ToggleOutlinePanel);
    harness.focus_editor(cx);
    let counts = harness.measure(cx, |cx, window| {
        for _ in 0..STEPS {
            cx.simulate_keystrokes(window, "down");
            cx.run_until_parked();
        }
    });
    assert!(
        counts.get("OutlineView").copied().unwrap_or(0) > 0,
        "the Outline did not follow the cursor: {counts:?}"
    );
    check("moving_the_cursor_with_outline", &counts);
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn moving_the_cursor(cx: &mut TestAppContext) {
    let harness = Harness::boot("moving_the_cursor", OpenFile::Main, cx);
    let counts = harness.measure(cx, |cx, window| {
        for _ in 0..STEPS {
            cx.simulate_keystrokes(window, "right");
            cx.run_until_parked();
        }
    });
    check("moving_the_cursor", &counts);
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_the_editor(cx: &mut TestAppContext) {
    let harness = Harness::boot("scrolling_the_editor", OpenFile::Long, cx);
    let counts = harness.measure(cx, |cx, window| {
        let mut window_cx = VisualTestContext::from_window(window, cx);
        for _ in 0..STEPS {
            window_cx.simulate_event(ScrollEvent {
                position: point(px(500.0), px(300.0)),
                delta: ScrollDelta::Pixels(point(px(0.0), px(-40.0))),
                modifiers: Modifiers::default(),
                ..ScrollEvent::default()
            });
        }
    });
    assert!(
        counts.get("editor_pane").copied().unwrap_or(0) > 0,
        "the scroll did not reach the editor: {counts:?}"
    );
    check("scrolling_the_editor", &counts);
}

/// Types one character per frame into the focused editor.
fn type_characters(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle) {
    for _ in 0..STEPS {
        cx.simulate_input(window, "a");
        cx.run_until_parked();
    }
}
