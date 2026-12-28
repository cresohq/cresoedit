//! Terminal tabs stay with their project: switching projects with the panel open shows a shell
//! in the new project's folder, and switching back shows the first shell, still running.
//!
//! This checks state with real shells, not renders, so it has no baseline entry.
#![expect(
    clippy::panic,
    reason = "test scenario: a broken fixture must fail the scenario"
)]

use std::path::PathBuf;
use std::time::Duration;

use creso_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile};
use crate::actions::ToggleTerminal;

/// Prints the name of the shell's folder between brackets, which the typed line does not show.
#[cfg(not(windows))]
const PRINT_FOLDER: &str = "echo \"[$(basename \"$PWD\")]\"\n";
#[cfg(windows)]
const PRINT_FOLDER: &str = "echo \"[$(Split-Path -Leaf $PWD)]\"\r";

fn wait_for_text(harness: &Harness, cx: &TestAppContext, what: &str, done: impl Fn(&str) -> bool) {
    let mut text = String::new();
    for _ in 0..1_500 {
        std::thread::sleep(Duration::from_millis(20));
        cx.executor().advance_clock(Duration::from_millis(300));
        cx.run_until_parked();
        text = harness.read_workspace(cx, |ws, cx| ws.terminal.read(cx).visible_text());
        if done(&text) {
            return;
        }
    }
    panic!("timed out waiting for {what}, visible text:\n{text}");
}

fn switch_to(harness: &Harness, cx: &TestAppContext, root: PathBuf) {
    harness.update_workspace(cx, move |workspace, window, cx| {
        workspace.open_project_async(&root, window, cx);
    });
    cx.run_until_parked();
}

fn folder_line(root: &std::path::Path) -> String {
    let name = root.file_name().unwrap_or_default().to_string_lossy();
    format!("[{name}]")
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn terminals_stay_with_their_project(cx: &mut TestAppContext) {
    let harness = Harness::boot("terminal_projects", OpenFile::Main, cx);
    let Some(first) = harness.read_workspace(cx, |ws, _| ws.launch_project_root()) else {
        panic!("the fixture project did not open");
    };
    let second = first.with_file_name("terminal_projects_other");
    std::fs::create_dir_all(&second).unwrap_or_else(|err| panic!("{err}"));
    let (first_line, second_line) = (folder_line(&first), folder_line(&second));

    cx.dispatch_action(harness.window, ToggleTerminal);
    wait_for_text(&harness, cx, "the first prompt", |text| {
        !text.trim().is_empty()
    });
    cx.simulate_input(harness.window, PRINT_FOLDER);
    wait_for_text(&harness, cx, "the first folder", |text| {
        text.contains(&first_line)
    });

    // The open panel shows a new shell, not the first project's.
    switch_to(&harness, cx, second.clone());
    wait_for_text(&harness, cx, "the second prompt", |text| {
        !text.trim().is_empty() && !text.contains(&first_line)
    });
    // Hiding and showing the panel focuses the same shell.
    cx.dispatch_action(harness.window, ToggleTerminal);
    cx.dispatch_action(harness.window, ToggleTerminal);
    cx.run_until_parked();
    cx.simulate_input(harness.window, PRINT_FOLDER);
    wait_for_text(&harness, cx, "the second folder", |text| {
        text.contains(&second_line)
    });

    // Back in the first project its shell is there with its output.
    switch_to(&harness, cx, first);
    wait_for_text(&harness, cx, "the first shell", |text| {
        text.contains(&first_line) && !text.contains(&second_line)
    });

    // Switching with the panel hidden shows the right shell when it opens again.
    cx.dispatch_action(harness.window, ToggleTerminal);
    switch_to(&harness, cx, second);
    cx.dispatch_action(harness.window, ToggleTerminal);
    wait_for_text(&harness, cx, "the second shell", |text| {
        text.contains(&second_line) && !text.contains(&first_line)
    });
}
