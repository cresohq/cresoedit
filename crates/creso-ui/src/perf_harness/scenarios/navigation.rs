//! Go Back / Go Forward through cursor jumps (#135).
//!
//! These replay jumps in a real workspace window and check where the caret lands; they do not
//! count renders, so they have no baseline entry.

use std::path::PathBuf;

use creso_kit::{
    Modifiers, MouseButton, NavigationDirection, TestAppContext, VisualTestContext, point, px,
};

use super::super::fixture::{Harness, OpenFile};
use crate::actions::{CloseTab, GoBack, GoForward};

/// File name and 0-based caret line in the focused pane; an empty name without an editor.
fn caret(harness: &Harness, cx: &TestAppContext) -> (String, u32) {
    let read = harness.read_workspace(cx, |workspace, cx| {
        let id = workspace.active_focused_doc_id()?;
        let name = workspace.tabs.document(id)?.path()?.file_name()?;
        let line = workspace
            .editors
            .get(&id)?
            .state
            .read(cx)
            .cursor_position()
            .line;
        Some((name.to_string_lossy().into_owned(), line))
    });
    read.unwrap_or_default()
}

fn at(name: &str, line: u32) -> (String, u32) {
    (String::from(name), line)
}

/// The path of the open `src/long.rs`.
fn long_path(harness: &Harness, cx: &TestAppContext) -> Option<PathBuf> {
    harness.read_workspace(cx, |workspace, _| {
        workspace
            .tabs
            .documents()
            .iter()
            .filter_map(|doc| doc.path())
            .find(|path| path.ends_with("long.rs"))
            .map(PathBuf::from)
    })
}

fn act(harness: &Harness, cx: &mut TestAppContext, action: impl creso_kit::Action) {
    cx.dispatch_action(harness.window, action);
    cx.run_until_parked();
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn go_back_and_forward_through_jumps(cx: &mut TestAppContext) {
    let harness = Harness::boot("go_back_and_forward", OpenFile::MainAndLong, cx);
    assert_eq!(caret(&harness, cx), at("main.rs", 0));
    let long = long_path(&harness, cx).unwrap_or_default();
    assert!(long.ends_with("long.rs"), "long.rs is not open");

    // A jump to another file, then a jump inside it (Quick Open's `:line`).
    let target = long.clone();
    harness.update_workspace(cx, move |workspace, window, cx| {
        workspace.open_file_at_location(target, 500, 1, window, cx);
    });
    assert_eq!(caret(&harness, cx), at("long.rs", 499));
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.jump_to_line_in_active_editor(1500, 1, window, cx);
    });
    assert_eq!(caret(&harness, cx), at("long.rs", 1499));

    act(&harness, cx, GoBack);
    assert_eq!(caret(&harness, cx), at("long.rs", 499));
    act(&harness, cx, GoBack);
    assert_eq!(caret(&harness, cx), at("main.rs", 0));
    act(&harness, cx, GoBack);
    assert_eq!(caret(&harness, cx), at("main.rs", 0), "nothing older");

    act(&harness, cx, GoForward);
    assert_eq!(caret(&harness, cx), at("long.rs", 499));
    act(&harness, cx, GoForward);
    assert_eq!(caret(&harness, cx), at("long.rs", 1499));

    // The mouse's back button.
    let mut window_cx = VisualTestContext::from_window(harness.window, cx);
    window_cx.simulate_mouse_down(
        point(px(500.0), px(300.0)),
        MouseButton::Navigate(NavigationDirection::Back),
        Modifiers::default(),
    );
    cx.run_until_parked();
    assert_eq!(caret(&harness, cx), at("long.rs", 499));

    // Going forward to a file whose tab was closed reopens it.
    act(&harness, cx, CloseTab);
    assert_eq!(caret(&harness, cx), at("main.rs", 0));
    act(&harness, cx, GoForward);
    assert_eq!(caret(&harness, cx), at("long.rs", 1499));

    // A new jump drops the forward entries.
    act(&harness, cx, GoBack);
    assert_eq!(caret(&harness, cx), at("main.rs", 0));
    harness.update_workspace(cx, move |workspace, window, cx| {
        workspace.open_file_at_location(long, 100, 1, window, cx);
    });
    assert_eq!(caret(&harness, cx), at("long.rs", 99));
    act(&harness, cx, GoForward);
    assert_eq!(caret(&harness, cx), at("long.rs", 99), "nothing newer");
    act(&harness, cx, GoBack);
    assert_eq!(caret(&harness, cx), at("main.rs", 0));
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_far_click_in_the_same_file_is_a_jump(cx: &mut TestAppContext) {
    let harness = Harness::boot("far_click_jump", OpenFile::Long, cx);
    assert_eq!(caret(&harness, cx), at("long.rs", 0));

    // Near the bottom of the window: well past the first lines of the file.
    let mut window_cx = VisualTestContext::from_window(harness.window, cx);
    window_cx.simulate_click(point(px(500.0), px(500.0)), Modifiers::default());
    cx.run_until_parked();
    let (_, clicked) = caret(&harness, cx);
    assert!(clicked >= 10, "the click landed on line {clicked}");

    act(&harness, cx, GoBack);
    assert_eq!(caret(&harness, cx), at("long.rs", 0));
    act(&harness, cx, GoForward);
    assert_eq!(caret(&harness, cx), at("long.rs", clicked));
}
