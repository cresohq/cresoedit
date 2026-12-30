//! The project list shows whether another computer is connected. A window that has none of its
//! projects open must show a change as well, without a mouse move. A window that shows a project of
//! another computer has the list too: it may be the only window, and the way back is there.

use std::path::PathBuf;

use creso_chats_client::computers::{ComputerState, PairingLink};
use creso_core::WindowSession;
use creso_kit::{TestAppContext, VisualTestContext};
use creso_ui_agents::away::{Computer, enlist_for_test};

use super::super::fixture::{Harness, OpenFile};
use crate::app_state;
use crate::git_panel::SidebarTab;

/// How often the content of the sidebar is drawn when something about a computer changes.
fn draws_after_a_change(harness: &Harness, cx: &mut TestAppContext) -> Option<u64> {
    let link = PairingLink::read("192.168.1.20").ok()?;
    let counts = harness.measure(cx, |cx, _| {
        cx.update(|cx| {
            let computer = Computer {
                id: "a1".into(),
                name: "Desk".into(),
                address: link.address,
                state: ComputerState::Revoked,
                about: None,
            };
            enlist_for_test(computer, None, cx);
        });
    });
    Some(counts.get("render_sidebar").copied().unwrap_or_default())
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_computer_that_changes_shows_in_the_project_list_at_once(cx: &mut TestAppContext) {
    let harness = Harness::boot("computers_in_project_list", OpenFile::Main, cx);
    for (tab, shown) in [(SidebarTab::Projects, true), (SidebarTab::Files, false)] {
        harness.update_workspace(cx, |ws, _, cx| {
            ws.sidebar_tab = tab;
            cx.notify();
        });
        let draws = draws_after_a_change(&harness, cx);
        assert_eq!(draws.map(|draws| draws > 0), Some(shown), "{tab:?}");
    }
}

/// The projects of the open windows, in the order the windows were opened.
fn shown_projects(cx: &TestAppContext) -> Vec<Option<PathBuf>> {
    cx.read(|cx| {
        let windows = app_state::open_windows(cx).into_iter();
        let shown = windows.filter_map(|window| window.workspace.upgrade());
        shown.map(|ws| ws.read(cx).launch_project_root()).collect()
    })
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
#[expect(clippy::panic, reason = "a missing window or row fails the test")]
fn the_only_window_shows_another_computer_and_still_leads_to_local_projects(
    cx: &mut TestAppContext,
) {
    const ROW: &str = "sidebar-pm-row-0";
    let harness = Harness::boot("computers_way_back", OpenFile::Main, cx);
    let local = harness.read_workspace(cx, |ws, _| ws.launch_project_root());
    assert!(local.is_some());
    let away = PathBuf::from("computer://a1/home/me/app");
    let session = WindowSession {
        project_path: Some(away.clone()),
        ..WindowSession::default()
    };
    cx.update(|cx| app_state::open_editor_window(Some(session), true, cx).detach());
    cx.run_until_parked();
    let closed = cx.update(|cx| {
        let window = harness.window;
        window.update(cx, |_, window, _| window.remove_window())
    });
    assert!(closed.is_ok());
    cx.run_until_parked();
    assert_eq!(shown_projects(cx), [Some(away.clone())]);

    let [window] = cx.windows()[..] else {
        panic!("only the window of the other computer is open");
    };
    let mut view = VisualTestContext::from_window(window, cx);
    let mut row = || {
        view.update(|window, _| window.refresh());
        view.run_until_parked();
        view.debug_bounds(ROW)
    };
    assert!(row().is_some(), "the project list shows");
    // The shortcuts of the sidebar and of the project list both hide it and show it again.
    for keys in ["secondary-b", "secondary-shift-p"] {
        cx.simulate_keystrokes(window, keys);
        assert!(row().is_none(), "{keys} hides the list");
        cx.simulate_keystrokes(window, keys);
        assert!(row().is_some(), "{keys} shows the list again");
    }
    // The second click finds the window that the first one opened.
    for _ in 0..2 {
        let Some(bounds) = row() else {
            panic!("the list still shows");
        };
        let mut click = VisualTestContext::from_window(window, cx);
        click.simulate_click(bounds.center(), creso_kit::Modifiers::default());
        click.run_until_parked();
        assert_eq!(shown_projects(cx), [Some(away.clone()), local.clone()]);
    }
}
