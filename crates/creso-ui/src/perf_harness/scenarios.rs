//! Render-count scenarios. Each replays one everyday interaction and checks the renders it causes.
//!
//! Scenario names are keys in `perf-baseline.json`; renaming one needs a baseline update.

use gpui_kit::component::input::{FoldRange, Position};
use gpui_kit::{Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px};

use super::fixture::{Harness, OpenFile, check};
use crate::actions::{ToggleGitPanel, ToggleSplitEditor};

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

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_with_sticky_scroll(cx: &mut TestAppContext) {
    // One scope around the whole file keeps a line pinned wherever the scroll ends.
    let harness = sticky_scroll_harness("scrolling_with_sticky_scroll", true, cx);
    let counts = harness.measure(cx, |cx, window| scroll_steps(cx, window, STEPS));
    assert!(
        counts.get("editor_pane").copied().unwrap_or(0) > 0,
        "the scroll did not reach the editor: {counts:?}"
    );
    harness.update_focused_editor(cx, |state, _, _| {
        assert!(state.sticky_line_count() > 0, "no line was pinned");
    });
    check("scrolling_with_sticky_scroll", &counts);
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_with_sticky_scroll(cx: &mut TestAppContext) {
    let harness = sticky_scroll_harness("typing_with_sticky_scroll", false, cx);
    // Line 85 at the top pins `1..=90`; type on line 95, between the scopes. (Without a grammar,
    // an edit drops the scopes around it, so typing inside one would unpin it.)
    harness.update_focused_editor(cx, |state, window, cx| {
        state.set_cursor_position(Position::new(95, 0), window, cx);
        let line_height = state.line_height().map_or(0.0, f32::from);
        state.set_scroll_y_f64(-85.0 * f64::from(line_height), cx);
    });
    let counts = harness.measure(cx, type_characters);
    assert!(harness.focused_text(cx).contains(&"a".repeat(STEPS)));
    harness.update_focused_editor(cx, |state, _, _| {
        assert!(state.sticky_line_count() > 0, "no line was pinned");
    });
    check("typing_with_sticky_scroll", &counts);
}

/// The long file with sticky scroll on and two nested scopes in every 100 lines, the way a
/// highlighter would report them (the harness has no grammar installed). `whole_file` adds a
/// scope around everything.
fn sticky_scroll_harness(scenario: &str, whole_file: bool, cx: &mut TestAppContext) -> Harness {
    let harness = Harness::boot_with(
        scenario,
        OpenFile::Long,
        |config| config.sticky_scroll = true,
        cx,
    );
    harness.update_focused_editor(cx, |state, _, cx| {
        let mut scopes: Vec<FoldRange> = whole_file
            .then(|| FoldRange::new(0, 1_999))
            .into_iter()
            .collect();
        for block in 0..20 {
            let start = block * 100 + 1;
            scopes.push(FoldRange::new(start, start + 89));
            scopes.push(FoldRange::new(start + 1, start + 49));
        }
        state.apply_highlighter_fold_candidates(scopes, cx);
        assert!(state.sticky_scroll().is_some(), "sticky scroll is not on");
    });
    harness
}

/// Scrolls the editor down 40 px per step.
fn scroll_steps(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle, steps: usize) {
    let mut window_cx = VisualTestContext::from_window(window, cx);
    for _ in 0..steps {
        window_cx.simulate_event(ScrollEvent {
            position: point(px(500.0), px(300.0)),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-40.0))),
            modifiers: Modifiers::default(),
            ..ScrollEvent::default()
        });
    }
}

/// Types one character per frame into the focused editor.
fn type_characters(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle) {
    for _ in 0..STEPS {
        cx.simulate_input(window, "a");
        cx.run_until_parked();
    }
}
