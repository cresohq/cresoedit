//! Other computers in the overview, and a window that goes to a project of one and comes back.
//!
//! The first scenario counts draws; the others check state.

use std::path::{Path, PathBuf};

use creso_chats_client::computers::{ComputerState, PairingLink};
use creso_core::WindowSession;
use creso_kit::TestAppContext;
use creso_ui_agents::away::{Computer, enlist_for_test};

use super::super::fixture::{Harness, OpenFile};
use crate::app_state;

/// Adds another computer to the list.
pub(super) fn enlist(state: ComputerState, cx: &TestAppContext) {
    let link = PairingLink::read("192.168.1.20");
    assert!(link.is_ok(), "{link:?}");
    let Ok(link) = link else { return };
    cx.update(|cx| {
        let computer = Computer {
            id: "a1".into(),
            name: "Desk".into(),
            address: link.address,
            state,
            about: None,
            path: None,
            only_relay: None,
        };
        enlist_for_test(computer, None, cx);
    });
    cx.run_until_parked();
}

/// A computer that changes must show without a mouse move, and cost nothing in a window that does
/// not list it.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_computer_that_changes_shows_in_the_overview_at_once(cx: &mut TestAppContext) {
    let harness = Harness::boot("computers_in_overview", OpenFile::Main, cx);
    for shown in [true, false] {
        harness.update_workspace(cx, |ws, _, cx| {
            ws.set_overview_open(shown, cx);
            cx.notify();
        });
        cx.run_until_parked();
        let counts = harness.measure(cx, |cx, _| enlist(ComputerState::Revoked, cx));
        let draws = counts.get("Overview").copied().unwrap_or_default();
        assert_eq!(draws > 0, shown, "{draws} draws");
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

pub(super) fn away() -> PathBuf {
    PathBuf::from("computer://a1/home/me/app")
}

/// What a window shows: its project, tabs, whether the conversation is in the middle, and whether
/// the terminal is open.
fn state(harness: &Harness, cx: &TestAppContext) -> (Option<PathBuf>, Vec<PathBuf>, bool, bool) {
    harness.read_workspace(cx, |ws, _| {
        (
            ws.shown_project().map(Path::to_path_buf),
            ws.open_file_paths(),
            ws.agent_fullscreen_open,
            ws.terminal_open,
        )
    })
}

pub(super) fn focus(harness: &Harness, project: &Path, cx: &TestAppContext) {
    harness.update_workspace(cx, |ws, window, cx| ws.focus_project(project, window, cx));
    cx.run_until_parked();
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_window_goes_to_another_computer_and_comes_back_as_it_was(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "computers_and_back",
        OpenFile::Main,
        |config| config.autosave = false,
        cx,
    );
    enlist(ComputerState::Connecting, cx);
    harness.focus_editor(cx);
    cx.simulate_input(harness.window, "unsaved_word ");
    let before = state(&harness, cx);
    assert!(!before.1.is_empty() && !before.2);

    focus(&harness, &away(), cx);
    assert!(!harness.has_dialog(cx), "backed-up text needs no question");
    assert_eq!(state(&harness, cx), (Some(away()), Vec::new(), true, false));
    harness.read_workspace(cx, |ws, cx| {
        assert!(ws.explorer.root_path().is_none());
        assert!(ws.git.repo.is_none() && !ws.shows_sidebar());
        assert_eq!(ws.chat().bound_agent_cwd(cx), away());
    });
    // What needs files says so and changes nothing.
    for keys in ["secondary-i", "secondary-b", "secondary-l", "secondary-y"] {
        cx.simulate_keystrokes(harness.window, keys);
        let now = state(&harness, cx);
        assert_eq!(now, (Some(away()), Vec::new(), true, false), "{keys}");
    }
    assert_eq!(shown_projects(cx), [Some(away())], "no second window");

    let local = before.0.clone().unwrap_or_default();
    focus(&harness, &local, cx);
    assert_eq!(state(&harness, cx), before);
    assert!(harness.focused_text(cx).contains("unsaved_word "));
    harness.read_workspace(cx, |ws, _| {
        assert!(ws.git.repo.is_some() && ws.shows_sidebar());
    });
}

/// Files that were still loading when the window left their project must not land on the other
/// computer, or later in another project.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn files_that_load_while_the_window_leaves_stay_away(cx: &TestAppContext) {
    let harness = Harness::boot("computers_late_files", OpenFile::Main, cx);
    enlist(ComputerState::Connecting, cx);
    let (local, opened, ..) = state(&harness, cx);
    let late = local.unwrap_or_default().join("README.md");
    harness.update_workspace(cx, |ws, window, cx| {
        ws.open_paths_async(vec![late.clone()], window, cx);
        ws.enter_away(&away(), window, cx);
    });
    cx.run_until_parked();
    assert_eq!(state(&harness, cx), (Some(away()), Vec::new(), true, false));
    assert!(!opened.contains(&late));
}

/// The only window may begin on another computer.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_window_that_begins_on_another_computer_leads_to_local_projects(cx: &mut TestAppContext) {
    let harness = Harness::boot("computers_way_back", OpenFile::Main, cx);
    let local = harness.read_workspace(cx, |ws, _| ws.launch_project_root());
    let session = WindowSession {
        project_path: Some(away()),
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
    assert_eq!(shown_projects(cx), [Some(away())]);

    let windows = cx.windows();
    assert_eq!(windows.len(), 1);
    if let [window] = windows[..] {
        cx.simulate_keystrokes(window, "secondary-shift-p");
        let bounds = |selector: &'static str, cx: &mut TestAppContext| {
            let mut view = creso_kit::VisualTestContext::from_window(window, cx);
            view.update(|window, _| window.refresh());
            view.run_until_parked();
            view.debug_bounds(selector)
        };
        assert!(bounds("overview", cx).is_some(), "the overview shows");
        // Choosing a project needs no mouse.
        cx.simulate_keystrokes(window, "down enter");
        cx.run_until_parked();
        assert_eq!(shown_projects(cx), [local], "in the same window");
    }
}
