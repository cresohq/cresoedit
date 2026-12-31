//! Find in the terminal (#138) in a real workspace window: the shortcut opens the bar on the
//! focused terminal, typing counts the matches in the scrollback, Enter scrolls to one, and Esc
//! gives the focus back to the terminal.
//!
//! These press the keys and check the result; they do not count renders, so they have no
//! baseline entry.

use std::time::Duration;

use creso_core::KeyOverrides;
use creso_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile};
use crate::actions::{KeyStyle, SHORTCUT_SPECS, ToggleTerminal, primary_key, resolve_binding};

/// The Find in Terminal key in effect, as keystrokes: `Cmd+F` on macOS, but `Ctrl+Shift+F` with
/// the Linux shortcut style, where `Ctrl+F` belongs to the shell.
fn find_in_terminal_key() -> String {
    let key = SHORTCUT_SPECS
        .iter()
        .find(|spec| spec.id == "find_in_terminal")
        .map_or_default(|spec| primary_key(spec, &KeyOverrides::default()));
    assert!(!key.is_empty(), "Find in Terminal has no default key");
    resolve_binding(&key, KeyStyle::current())
}

/// Lets the real shell run, then the panel's poller and searches catch up.
fn settle(cx: &TestAppContext) {
    std::thread::sleep(Duration::from_millis(20));
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
}

/// Waits until `done` holds for the terminal panel. PowerShell can take many seconds to start on
/// a loaded Windows machine; the wait ends as soon as the state is there.
fn wait_for(
    harness: &Harness,
    cx: &TestAppContext,
    what: &str,
    done: impl Fn(&crate::terminal_panel::TerminalView) -> bool,
) {
    let check = || harness.read_workspace(cx, |workspace, cx| done(workspace.terminal.read(cx)));
    for _ in 0..1_500 {
        settle(cx);
        if check() {
            return;
        }
    }
    let (label, text) = harness.read_workspace(cx, |workspace, cx| {
        let terminal = workspace.terminal.read(cx);
        (terminal.find_label(), terminal.visible_text())
    });
    assert!(
        check(),
        "timed out waiting for {what}: label {label:?}, visible text:\n{text}"
    );
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn terminal_stays_beside_the_chat_archive(cx: &mut TestAppContext) {
    let harness = Harness::boot("terminal_in_chat", OpenFile::Main, cx);
    cx.dispatch_action(harness.window, crate::actions::ToggleAgentFullscreen);
    cx.run_until_parked();
    cx.dispatch_action(harness.window, ToggleTerminal);
    let mut view = creso_kit::VisualTestContext::from_window(harness.window, cx);
    view.update(|window, _| window.refresh());
    view.run_until_parked();
    let archive = view.debug_bounds("ai-full-rail-archive");
    let handle = view.debug_bounds("terminal-resize-handle");
    assert!(archive.is_some() && handle.is_some());
    let archive = archive.unwrap_or_default();
    let handle = handle.unwrap_or_default();
    assert!(archive.right() <= handle.left());
    assert!(archive.bottom() > handle.top());
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn finding_in_the_terminal_scrollback(cx: &mut TestAppContext) {
    let harness = Harness::boot("terminal_find", OpenFile::Main, cx);
    cx.dispatch_action(harness.window, ToggleTerminal);
    settle(cx);
    let focused = harness.read_window(cx, |workspace, window, cx| {
        workspace.terminal.read(cx).is_focused(window)
    });
    assert!(focused, "the terminal did not take the focus");

    // Input sent before the shell shows its prompt is echoed twice, which adds a match.
    wait_for(&harness, cx, "the shell prompt", |terminal| {
        !terminal.visible_text().trim().is_empty()
    });

    // Enough output to push the first match far up into the scrollback.
    #[cfg(windows)]
    {
        // The default shell of a Windows terminal is PowerShell.
        // A short prompt keeps the command on one row: a wrapped row splits the words it finds.
        cx.simulate_input(harness.window, "function prompt {'>'}\r");
        wait_for(&harness, cx, "the short prompt", |terminal| {
            terminal
                .visible_text()
                .lines()
                .any(|line| line.trim() == ">")
        });
        cx.simulate_input(
            harness.window,
            "echo 'needle top'; 1..300; echo 'NEEDLE bottom'\r",
        );
    }
    #[cfg(not(windows))]
    cx.simulate_input(
        harness.window,
        "printf 'needle top\\n'; seq 1 300; printf 'NEEDLE bottom\\n'\n",
    );
    wait_for(&harness, cx, "the command's output", |terminal| {
        terminal.visible_text().contains("NEEDLE bottom")
    });

    let find_key = find_in_terminal_key();
    cx.simulate_keystrokes(harness.window, &find_key);
    settle(cx);
    let (label, field_focused) = harness.read_window(cx, |workspace, window, cx| {
        let terminal = workspace.terminal.read(cx);
        (terminal.find_label(), terminal.find_has_focus(window, cx))
    });
    assert_eq!(
        label.as_deref(),
        Some(""),
        "the shortcut did not open the bar"
    );
    assert!(field_focused, "the find field did not take the focus");

    // The typed command line also says "needle" twice, so count after the output only.
    cx.simulate_input(harness.window, "bottom");
    wait_for(&harness, cx, "the match count", |terminal| {
        terminal
            .find_label()
            .is_some_and(|label| label.ends_with("of 2"))
    });

    // The Find in Terminal key inside the bar selects the query, so typing replaces it.
    cx.simulate_keystrokes(harness.window, &find_key);
    settle(cx);
    cx.simulate_input(harness.window, "needle top");
    wait_for(&harness, cx, "the top match", |terminal| {
        terminal
            .find_label()
            .is_some_and(|label| label.contains("of"))
    });
    // Step to the match in the scrollback: the panel scrolls up to show it.
    let mut scrolled = false;
    for _ in 0..3 {
        cx.simulate_keystrokes(harness.window, "enter");
        settle(cx);
        settle(cx);
        scrolled = harness.read_workspace(cx, |workspace, cx| {
            let terminal = workspace.terminal.read(cx);
            terminal.scroll_offset() > 0 && terminal.visible_text().contains("needle top")
        });
        if scrolled {
            break;
        }
    }
    assert!(
        scrolled,
        "Enter did not scroll the match in the scrollback into view"
    );

    let field_focused = harness.read_window(cx, |workspace, window, cx| {
        workspace.terminal.read(cx).find_has_focus(window, cx)
    });
    assert!(
        field_focused,
        "the find field lost the focus while stepping"
    );
    cx.simulate_keystrokes(harness.window, "escape");
    settle(cx);
    let (label, focused) = harness.read_window(cx, |workspace, window, cx| {
        let terminal = workspace.terminal.read(cx);
        (terminal.find_label(), terminal.is_focused(window))
    });
    assert_eq!(label, None, "Esc did not close the bar");
    assert!(focused, "Esc did not give the focus back to the terminal");
}
