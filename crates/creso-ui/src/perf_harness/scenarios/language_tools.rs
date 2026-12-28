//! Typing with an extension's diagnostics source or color tool attached: the problems move with
//! the text and are drawn from the editor's own decorations, colors move with the text, so typing
//! keeps the ordinary typing budget.

use creso_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile, check};
use super::{STEPS, scroll_editor, type_characters};

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_with_language_tool(cx: &mut TestAppContext) {
    let harness = Harness::boot("typing_with_language_tool", OpenFile::Main, cx);
    let mut attached = false;
    harness.update_workspace(cx, |workspace, _, cx| {
        attached = crate::language_tools::perf::attach_fake_source(workspace, cx);
    });
    assert!(attached, "no focused editor");
    let before = harness.read_workspace(cx, |workspace, _| {
        crate::language_tools::perf::focused_problems(workspace)
    });
    assert!(before > 0, "the source reported nothing");
    harness.focus_editor(cx);
    let counts = harness.measure(cx, type_characters);
    assert!(harness.focused_text(cx).starts_with(&"a".repeat(STEPS)));
    let after = harness.read_workspace(cx, |workspace, _| {
        crate::language_tools::perf::focused_problems(workspace)
    });
    assert_eq!(after, before, "typing lost problems");
    // A separate baseline would let the language tool introduce extra renders.
    if !super::super::baseline::update_requested() {
        check("typing_single_pane", &counts);
    }
}

/// Typing with the Color Picker's swatches drawn: colors move with the text, and the workspace
/// redraws only when a report changes them, so typing keeps the ordinary typing budget.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_with_color_tool(cx: &mut TestAppContext) {
    let harness = Harness::boot("typing_with_color_tool", OpenFile::Main, cx);
    let mut attached = false;
    harness.update_workspace(cx, |workspace, _, cx| {
        attached = crate::language_tools::perf::attach_fake_colors(workspace, cx);
    });
    assert!(attached, "no focused editor");
    let before = harness.read_workspace(cx, |workspace, _| {
        crate::language_tools::perf::focused_colors(workspace)
    });
    assert!(before > 1, "the color tool reported nothing");
    harness.focus_editor(cx);
    let counts = harness.measure(cx, type_characters);
    assert!(harness.focused_text(cx).starts_with(&"a".repeat(STEPS)));
    let after = harness.read_workspace(cx, |workspace, _| {
        crate::language_tools::perf::focused_colors(workspace)
    });
    assert_eq!(after, before, "typing lost colors");
    if !super::super::baseline::update_requested() {
        check("typing_single_pane", &counts);
    }
}

/// Typing with a few thousand decorations: gutter icons and hints are asked for the visible rows
/// only and move with the text, so typing keeps the ordinary typing budget.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_with_decorations(cx: &mut TestAppContext) {
    let harness = Harness::boot("typing_with_decorations", OpenFile::Long, cx);
    let before = attach_decorations(&harness, cx);
    harness.focus_editor(cx);
    let counts = harness.measure(cx, type_characters);
    assert!(harness.focused_text(cx).starts_with(&"a".repeat(STEPS)));
    let after = harness.read_workspace(cx, |workspace, _| {
        crate::language_tools::perf::focused_decorations(workspace)
    });
    assert_eq!(after, before, "typing lost decorations");
    if !super::super::baseline::update_requested() {
        check("typing_single_pane", &counts);
    }
}

/// Scrolling through a few thousand decorations keeps the ordinary scrolling budget.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_with_decorations(cx: &mut TestAppContext) {
    let harness = Harness::boot("scrolling_with_decorations", OpenFile::Long, cx);
    attach_decorations(&harness, cx);
    let counts = harness.measure(cx, scroll_editor);
    assert!(
        counts.get("editor_pane").copied().unwrap_or(0) > 0,
        "the scroll did not reach the editor: {counts:?}"
    );
    if !super::super::baseline::update_requested() {
        check("scrolling_the_editor", &counts);
    }
}

fn attach_decorations(harness: &Harness, cx: &TestAppContext) -> usize {
    let mut attached = None;
    harness.update_workspace(cx, |workspace, _, cx| {
        attached = crate::language_tools::perf::attach_fake_decorations(workspace, cx);
    });
    let count = attached.unwrap_or(0);
    assert!(count > 1_000, "only {count} decorations");
    count
}
