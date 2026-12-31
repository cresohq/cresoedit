//! Default keys of customizable actions work in a real workspace window (#120): the Open Creso
//! Pilot shortcut, and Quick Open's second key now that it is one of its default keys.
//!
//! These press the keys and check what opens; they do not count renders, so they have no
//! baseline entry.

use creso_i18n::tr;
use creso_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile};
use crate::modals::ActiveModal;

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn chat_start_survives_restoring_and_browsing_tabs(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "chat_start",
        OpenFile::MainAndLong,
        |config| config.agent_fullscreen_start = true,
        cx,
    );
    let state = |cx: &TestAppContext| {
        harness.read_workspace(cx, |ws, _| {
            (
                ws.agent_fullscreen_open,
                ws.config.agent_fullscreen_start,
                ws.tabs.documents().len(),
            )
        })
    };
    assert_eq!(state(cx), (true, true, 2));
    harness.update_workspace(cx, |ws, window, cx| {
        if let Some(id) = ws.active_focused_doc_id() {
            ws.activate_open_tab(id, window, cx);
        }
    });
    let close = |cx: &TestAppContext| {
        harness.update_workspace(cx, |ws, window, cx| {
            if let Some(id) = ws.active_focused_doc_id() {
                ws.request_close_tab_in_pane(ws.layout.focused_pane(), id, window, cx);
            }
        });
    };
    close(cx);
    assert_eq!(state(cx), (false, true, 1));
    close(cx);
    assert_eq!(state(cx), (true, true, 0));
    harness.click(cx, "status-workspace-view");
    assert_eq!(state(cx), (false, false, 0));
    cx.simulate_keystrokes(harness.window, "secondary-i");
    cx.run_until_parked();
    assert_eq!(state(cx), (true, true, 0));
}

/// Whether the fullscreen AI workspace is open, and whether it shows Creso Pilot.
fn pilot_state(harness: &Harness, cx: &TestAppContext) -> (bool, bool) {
    harness.read_workspace(cx, |workspace, cx| {
        (
            workspace.agent_fullscreen_open,
            workspace.agent_panel.read(cx).shows_pilot(),
        )
    })
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_pilot_shortcut_opens_creso_pilot_and_closes_it_again(cx: &mut TestAppContext) {
    let harness = Harness::boot("pilot_shortcut", OpenFile::Main, cx);
    assert_eq!(pilot_state(&harness, cx), (false, false));

    cx.simulate_keystrokes(harness.window, "secondary-alt-p");
    cx.run_until_parked();
    assert_eq!(
        pilot_state(&harness, cx),
        (true, true),
        "the shortcut did not open Creso Pilot in the fullscreen AI workspace"
    );

    cx.simulate_keystrokes(harness.window, "secondary-alt-p");
    cx.run_until_parked();
    assert!(
        !pilot_state(&harness, cx).0,
        "pressing it again did not close the fullscreen AI workspace"
    );
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_pilot_shortcut_only_says_why_while_pilot_is_turned_off(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "pilot_shortcut_off",
        OpenFile::Main,
        |config| config.ai_workspace.pilot = false,
        cx,
    );
    cx.simulate_keystrokes(harness.window, "secondary-alt-p");
    cx.run_until_parked();
    assert_eq!(pilot_state(&harness, cx), (false, false));
    let notice = harness.read_workspace(cx, |workspace, _| {
        workspace.status_notice().map(|notice| notice.0.to_owned())
    });
    assert_eq!(notice, Some(String::from(tr!("pilot.project.turned_off"))));
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn quick_open_still_opens_with_its_second_default_key(cx: &mut TestAppContext) {
    let harness = Harness::boot("quick_open_second_key", OpenFile::Main, cx);
    cx.simulate_keystrokes(harness.window, "secondary-p");
    cx.run_until_parked();
    let opened = harness.read_workspace(cx, |workspace, _| {
        matches!(workspace.modal.active, Some(ActiveModal::QuickOpen { .. }))
    });
    assert!(opened, "the second key of Quick Open did nothing");
}
