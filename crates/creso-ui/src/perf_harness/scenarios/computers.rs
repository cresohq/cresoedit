//! The project list shows whether another computer is connected. A window that has none of its
//! projects open must show a change as well, without a mouse move.

use creso_chats_client::computers::{ComputerState, PairingLink};
use creso_kit::TestAppContext;
use creso_ui_agents::away::{Computer, enlist_for_test};

use super::super::fixture::{Harness, OpenFile};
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
