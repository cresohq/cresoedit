//! Turning off "Outline in sidebar" (#154) in a real workspace window: the Outline shortcut
//! does nothing, an open Outline gives way to Files, the Quick Open command is gone, and turning
//! it on again, here or in another window, brings everything back.
//!
//! These press keys and check the sidebar; they do not count renders, so they have no baseline
//! entry.

use creso_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile};
use crate::git_panel::SidebarTab;

const OUTLINE_KEY: &str = "secondary-shift-e";

fn sidebar_tab(harness: &Harness, cx: &TestAppContext) -> SidebarTab {
    harness.read_workspace(cx, |workspace, _| workspace.sidebar_tab)
}

fn press_outline_key(harness: &Harness, cx: &mut TestAppContext) {
    cx.simulate_keystrokes(harness.window, OUTLINE_KEY);
    cx.run_until_parked();
}

fn offers_outline_command(harness: &Harness, cx: &TestAppContext) -> bool {
    harness.read_workspace(cx, |workspace, cx| {
        !workspace.quick_open_items(">outline", cx).is_empty()
    })
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn turning_the_outline_off_and_on_again(cx: &mut TestAppContext) {
    let harness = Harness::boot("outline_setting", OpenFile::Main, cx);
    harness.focus_editor(cx);
    press_outline_key(&harness, cx);
    assert_eq!(sidebar_tab(&harness, cx), SidebarTab::Outline);
    assert!(offers_outline_command(&harness, cx));

    harness.update_workspace(cx, |workspace, _, cx| {
        workspace.set_outline_sidebar(false, cx);
    });
    assert_eq!(
        sidebar_tab(&harness, cx),
        SidebarTab::Files,
        "turning the Outline off left it showing"
    );
    assert!(!offers_outline_command(&harness, cx));
    harness.focus_editor(cx);
    press_outline_key(&harness, cx);
    assert_eq!(
        sidebar_tab(&harness, cx),
        SidebarTab::Files,
        "the shortcut opened a turned-off Outline"
    );

    // Another window turns it back on: the shortcut and the command work again.
    let mut config = harness.read_workspace(cx, |workspace, _| workspace.config.clone());
    config.outline_sidebar = true;
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.sync_shared_config(config, window, cx);
    });
    assert!(offers_outline_command(&harness, cx));
    harness.focus_editor(cx);
    press_outline_key(&harness, cx);
    assert_eq!(sidebar_tab(&harness, cx), SidebarTab::Outline);

    // Another window turns it off while the Outline is showing.
    let mut config = harness.read_workspace(cx, |workspace, _| workspace.config.clone());
    config.outline_sidebar = false;
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.sync_shared_config(config, window, cx);
    });
    assert_eq!(sidebar_tab(&harness, cx), SidebarTab::Files);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_window_opened_with_the_outline_off_has_no_outline(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "outline_setting_off",
        OpenFile::Main,
        |config| config.outline_sidebar = false,
        cx,
    );
    assert_ne!(sidebar_tab(&harness, cx), SidebarTab::Outline);
    harness.focus_editor(cx);
    press_outline_key(&harness, cx);
    assert_ne!(sidebar_tab(&harness, cx), SidebarTab::Outline);
    assert!(!offers_outline_command(&harness, cx));
}
