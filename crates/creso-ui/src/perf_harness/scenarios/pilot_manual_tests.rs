//! Creso Pilot's manual tests can be selected and copied (#122): the heading and the Markdown
//! notes by dragging and `Cmd+C`, a code block through its Copy button.
//!
//! This drives the real Pilot view and checks the clipboard; it does not count renders, so it
//! has no baseline entry.
#![expect(
    clippy::panic,
    reason = "test scenario: a missing element or a failed setup must fail the scenario"
)]

use creso_kit::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};

use super::super::fixture::{Harness, OpenFile};

const LIST: &str = "# Manual tests

## [ ] #12 Add dark mode

1. Start the app with `cargo run` first.
2. Then run:

```sh
defaults write -g AppleInterfaceStyle Dark
```

## [x] #13 Tested entry

Hidden while tested.
";

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn pilot_manual_tests_can_be_selected_and_copied(cx: &mut TestAppContext) {
    let harness = Harness::boot("pilot_manual_tests", OpenFile::Main, cx);
    cx.simulate_keystrokes(harness.window, "secondary-alt-p");
    cx.run_until_parked();
    let pilot = harness.read_workspace(cx, |workspace, cx| {
        workspace.agent_panel.read(cx).pilot_for_perf(cx)
    });
    let Some(pilot) = pilot else {
        panic!("the shortcut did not open Creso Pilot");
    };
    let path = cx.read(|cx| pilot.read(cx).manual_tests_path());
    // `boot` checked that this is the sandbox HOME.
    #[expect(clippy::disallowed_methods, reason = "test setup in the sandbox HOME")]
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, LIST));
    assert!(written.is_ok(), "{}: {written:?}", path.display());
    cx.update(|cx| pilot.update(cx, |pilot, cx| pilot.reload_manual_tests(cx)));
    cx.run_until_parked();

    let mut window_cx = VisualTestContext::from_window(harness.window, cx);
    window_cx.update(|window, _| window.refresh());
    window_cx.run_until_parked();
    assert!(
        window_cx.debug_bounds("pilot-test-notes-1").is_none(),
        "the notes of a tested entry are shown"
    );

    let Some(copy) = window_cx.debug_bounds("markdown-code-copy") else {
        panic!("the code block in the notes has no Copy button");
    };
    window_cx.simulate_click(copy.center(), Modifiers::default());
    assert_eq!(
        clipboard(&window_cx),
        "defaults write -g AppleInterfaceStyle Dark"
    );

    let Some(heading) = window_cx.debug_bounds("pilot-test-heading-0") else {
        panic!("the first entry has no heading");
    };
    drag_and_copy(
        &mut window_cx,
        heading.left() + px(1.0),
        heading.right() - px(1.0),
        heading.center().y,
        heading.center().y,
    );
    assert_eq!(clipboard(&window_cx), "#12 Add dark mode");

    let Some(notes) = window_cx.debug_bounds("pilot-test-notes-0") else {
        panic!("the first entry shows no notes");
    };
    // Start inside the first step's text (not on its number) and end on the second step.
    drag_and_copy(
        &mut window_cx,
        notes.left() + px(40.0),
        notes.right() - px(1.0),
        notes.top() + px(8.0),
        notes.top() + px(30.0),
    );
    let copied = clipboard(&window_cx);
    assert!(
        copied.contains("the app with cargo run first.") && copied.contains("Then run:"),
        "dragging over the notes {notes:?} copied {copied:?}"
    );

    let entries = window_cx.read(|cx| {
        let list = pilot.read(cx).manual_tests();
        list.entries.iter().map(|e| e.tested).collect::<Vec<_>>()
    });
    assert_eq!(entries, [false, true], "selecting text changed the list");
}

/// Drags with the left button from `(x0, y0)` to `(x1, y1)` and presses `Cmd+C`.
fn drag_and_copy(
    cx: &mut VisualTestContext,
    x0: creso_kit::Pixels,
    x1: creso_kit::Pixels,
    y0: creso_kit::Pixels,
    y1: creso_kit::Pixels,
) {
    let start = point(x0, y0);
    let end = point(x1, y1);
    // Draw between the events like a real drag, so the selection sees each frame's layout.
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_keystrokes("secondary-c");
    cx.run_until_parked();
}

fn clipboard(cx: &VisualTestContext) -> String {
    cx.read(creso_kit::App::read_from_clipboard)
        .and_then(|item| item.text())
        .unwrap_or_default()
}
