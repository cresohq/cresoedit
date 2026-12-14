//! Typing with an extension's diagnostics source or color tool attached: the problems move with
//! the text and are drawn from the editor's own decorations, colors move with the text, so typing
//! keeps the ordinary typing budget.

use gpui_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile, check};
use super::{STEPS, type_characters};

#[gpui_kit::test]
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
#[gpui_kit::test]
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
