//! The switch between the agent and the editor, and the overview of all projects beside both.

use std::path::{Path, PathBuf};

use creso_kit::{TestAppContext, VisualTestContext};

use super::super::fixture::{Harness, OpenFile, check, swipe};
use crate::app_state;

/// From the middle of the menu button to the middle of the third item of its menu.
const MENU_ITEM_Y: f32 = 87.0;

/// Saves `count` more projects beside the one of `harness`.
pub(super) fn add_projects(harness: &Harness, count: usize, cx: &TestAppContext) -> Vec<PathBuf> {
    add_named_projects(harness, "other", count, cx)
}

/// Like [`add_projects`] with names of their own, for a scenario that leaves chats in them: those
/// are saved, and other scenarios use the same folders.
#[expect(clippy::disallowed_methods, reason = "test: writes a fixture")]
pub(super) fn add_named_projects(
    harness: &Harness,
    name: &str,
    count: usize,
    cx: &TestAppContext,
) -> Vec<PathBuf> {
    let first = harness.read_workspace(cx, |ws, _| ws.launch_project_root());
    let first = first.unwrap_or_default();
    let projects: Vec<_> = (0..count)
        .map(|index| first.with_file_name(format!("{name}-{index:03}")))
        .collect();
    for project in &projects {
        let written = std::fs::create_dir_all(project)
            .and_then(|()| std::fs::write(project.join("notes.md"), "# Notes\n"));
        assert!(written.is_ok(), "{written:?}");
        let added = cx.update(|cx| app_state::add_or_open_project_with_status(project, cx));
        assert!(added.is_ok(), "{added:?}");
    }
    cx.run_until_parked();
    projects
}

pub(super) fn open_overview(harness: &Harness, cx: &mut TestAppContext) {
    cx.simulate_keystrokes(harness.window, "secondary-shift-p");
    cx.run_until_parked();
}

/// Whether the keys go to the search of the overview.
fn overview_has_focus(harness: &Harness, cx: &TestAppContext) -> bool {
    harness.read_window(cx, |_, window, _| {
        let contexts = window.context_stack();
        contexts.iter().any(|context| context.contains("Overview"))
    })
}

/// Project, whether the conversation is in the middle, whether the overview shows, and whether the
/// chat is on the screen.
pub(super) fn shown(harness: &Harness, cx: &TestAppContext) -> (PathBuf, bool, bool, bool) {
    harness.read_workspace(cx, |ws, _| {
        let places = ws.chat().places();
        let project = ws.shown_project().map(Path::to_path_buf);
        (
            project.unwrap_or_default(),
            places.agent,
            places.overview,
            places.has_chat(),
        )
    })
}

/// Its button shows while the mouse is over the project.
fn click_focus_button(harness: &Harness, cx: &TestAppContext) {
    let button = "overview-focus-other-000";
    assert!(
        origin(harness, button, cx).is_none(),
        "shown without a mouse"
    );
    let mut view = VisualTestContext::from_window(harness.window, cx);
    let row = view.debug_bounds("overview-project-other-000");
    let over = row.unwrap_or_default().center();
    view.simulate_mouse_move(over, None, creso_kit::Modifiers::default());
    view.run_until_parked();
    harness.click(cx, button);
}

/// Where the first element with `selector` is.
pub(super) fn origin(
    harness: &Harness,
    selector: &'static str,
    cx: &TestAppContext,
) -> Option<(f32, f32)> {
    let mut view = VisualTestContext::from_window(harness.window, cx);
    view.update(|window, _| window.refresh());
    view.run_until_parked();
    let bounds = view.debug_bounds(selector)?;
    Some((bounds.origin.x.into(), bounds.origin.y.into()))
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_overview_stays_when_the_view_changes(cx: &mut TestAppContext) {
    let harness = Harness::boot("focus_views", OpenFile::Main, cx);
    let others = add_projects(&harness, 2, cx);
    let (first, ..) = shown(&harness, cx);
    open_overview(&harness, cx);
    assert!(overview_has_focus(&harness, cx), "beside the code");
    assert_eq!(shown(&harness, cx), (first.clone(), false, true, false));
    assert!(origin(&harness, "overview-project-other-000", cx).is_some());
    cx.simulate_keystrokes(harness.window, "secondary-i");
    cx.run_until_parked();
    assert_eq!(shown(&harness, cx), (first, true, true, true));
    assert!(origin(&harness, "overview-project-other-000", cx).is_some());

    // The button shows the project in the view of the window, and only then the window changes.
    click_focus_button(&harness, cx);
    cx.run_until_parked();
    let other = others.first().cloned().unwrap_or_default();
    assert_eq!(shown(&harness, cx), (other.clone(), true, false, true));
    cx.simulate_keystrokes(harness.window, "secondary-i");
    cx.run_until_parked();
    let (project, agent, overview, _) = shown(&harness, cx);
    assert_eq!((project, agent, overview), (other, false, false));

    // Looking at the chats of a project does not open it.
    open_overview(&harness, cx);
    harness.click(cx, "overview-project-other-001");
    cx.run_until_parked();
    let (project, .., overview, _) = shown(&harness, cx);
    assert_eq!(project, others.first().cloned().unwrap_or_default());
    assert!(overview);

    // Focusing the project that is shown already leads back to its chat.
    click_focus_button(&harness, cx);
    cx.run_until_parked();
    assert_eq!(
        (shown(&harness, cx).2, shown(&harness, cx).3),
        (false, true)
    );
}

/// The chat sidebar hides and comes back with what it showed. The view stays.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_chat_sidebar_hides_and_comes_back_as_it_was(cx: &mut TestAppContext) {
    let harness = Harness::boot("focus_sidebar", OpenFile::Main, cx);
    add_projects(&harness, 1, cx);
    let press = |keys: &str, cx: &mut TestAppContext| {
        cx.simulate_keystrokes(harness.window, keys);
        cx.run_until_parked();
    };
    // Whether the agent shows, and whether the switch of the sidebar and its list do.
    let state = |cx: &TestAppContext| {
        (
            shown(&harness, cx).1,
            origin(&harness, "navigation-header", cx).is_some(),
            origin(&harness, "overview-project-other-000", cx).is_some(),
        )
    };
    assert_eq!(state(cx), (false, true, false));
    press("secondary-l", cx);
    assert_eq!(state(cx), (false, false, false));
    press("secondary-l", cx);
    assert_eq!(state(cx), (false, true, false));
    open_overview(&harness, cx);
    press("secondary-l", cx);
    assert_eq!(state(cx), (false, false, false), "all projects hide too");
    press("secondary-l", cx);
    assert_eq!(state(cx), (false, true, true), "and come back");
    open_overview(&harness, cx);

    press("secondary-i", cx);
    let list = |cx: &TestAppContext| origin(&harness, "ai-full-rail-active-list", cx).is_some();
    assert!(list(cx));
    press("secondary-l", cx);
    // The switch moves to the bar at the top.
    assert_eq!(state(cx), (true, true, false));
    assert!(!list(cx));
    open_overview(&harness, cx);
    press("secondary-l", cx);
    assert_eq!(state(cx), (true, true, false));
    assert!(
        !overview_has_focus(&harness, cx),
        "keys must not go to a hidden field"
    );
    press("secondary-l", cx);
    assert_eq!(state(cx), (true, true, true));
    open_overview(&harness, cx);
    assert!(list(cx), "the chats are below");
}

/// A project that is set aside waits in a closed folder, and a search still finds it.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_project_can_be_set_aside(cx: &mut TestAppContext) {
    let harness = Harness::boot("focus_aside", OpenFile::Main, cx);
    let others = add_projects(&harness, 2, cx);
    open_overview(&harness, cx);
    let rows = |cx: &TestAppContext| {
        [
            "overview-project-other-000",
            "overview-project-other-001",
            "overview-aside",
        ]
        .map(|row| origin(&harness, row, cx).is_some())
    };
    assert_eq!(rows(cx), [true, true, false]);
    let other = others.first().cloned().unwrap_or_default();
    assert!(cx.update(|cx| app_state::toggle_project_aside(&other, cx)));
    cx.run_until_parked();
    assert_eq!(rows(cx), [false, true, true]);
    harness.click(cx, "overview-aside");
    cx.run_until_parked();
    assert_eq!(rows(cx), [true, true, true]);
    harness.click(cx, "overview-aside");
    cx.run_until_parked();
    assert_eq!(rows(cx), [false, true, true]);
    cx.simulate_input(harness.window, "other-000");
    cx.run_until_parked();
    assert_eq!(rows(cx), [true, false, false]);
}

/// The menu of a project stays open while the mouse goes from its row to an item over other rows.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_menu_of_a_project_outlives_the_hover(cx: &mut TestAppContext) {
    let harness = Harness::boot("focus_menu", OpenFile::Main, cx);
    let others = add_projects(&harness, 6, cx);
    open_overview(&harness, cx);
    let other = others.last().cloned().unwrap_or_default();
    let mut view = VisualTestContext::from_window(harness.window, cx);
    view.update(|window, _| window.refresh());
    view.run_until_parked();
    let none = creso_kit::Modifiers::default();
    let row = view.debug_bounds("overview-project-other-005");
    view.simulate_mouse_move(row.unwrap_or_default().center(), None, none);
    view.run_until_parked();
    harness.click(cx, "overview-menu-other-005");
    let button = view.debug_bounds("overview-menu-other-005");
    let button = button.unwrap_or_default();
    // The third item: open in a new window, pin, set aside.
    let item = button.center() + creso_kit::point(creso_kit::px(30.0), creso_kit::px(MENU_ITEM_Y));
    view.simulate_mouse_move(item, None, none);
    view.run_until_parked();
    view.update(|window, _| window.refresh());
    view.run_until_parked();
    view.simulate_click(item, none);
    view.run_until_parked();
    let is_aside = cx.update(|cx| {
        let entry = app_state::project_store(cx).get(&other).cloned();
        entry.is_some_and(|entry| entry.set_aside)
    });
    assert!(is_aside, "the menu was gone");
}

/// The last choice counts, also when it is the project that is still shown.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_choice_can_be_taken_back_before_the_project_is_open(cx: &mut TestAppContext) {
    let harness = Harness::boot("focus_taken_back", OpenFile::Main, cx);
    let others = add_projects(&harness, 1, cx);
    let (first, ..) = shown(&harness, cx);
    let tabs = harness.read_workspace(cx, |ws, _| ws.open_file_paths());
    open_overview(&harness, cx);
    harness.update_workspace(cx, |ws, window, cx| {
        for project in others.iter().chain([&first]) {
            ws.focus_project(project, window, cx);
        }
    });
    cx.run_until_parked();
    assert_eq!(shown(&harness, cx), (first, false, false, true));
    harness.read_workspace(cx, |ws, _| assert_eq!(ws.open_file_paths(), tabs));
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_markdown_preview_comes_back_with_its_project(cx: &TestAppContext) {
    let harness = Harness::boot("focus_preview", OpenFile::Main, cx);
    let others = add_projects(&harness, 1, cx);
    let (first, ..) = shown(&harness, cx);
    let other = others.first().cloned().unwrap_or_default();
    let open = |project: &Path, cx: &TestAppContext| {
        harness.update_workspace(cx, |ws, window, cx| ws.focus_project(project, window, cx));
        cx.run_until_parked();
    };
    let previews = |cx: &TestAppContext| {
        harness.read_workspace(cx, |ws, _| {
            let active = ws.active_focused_doc_id();
            let shows = active.is_some_and(|id| ws.markdown_previews.contains_key(&id));
            (ws.markdown_previews.len(), shows)
        })
    };
    open(&other, cx);
    harness.update_workspace(cx, |ws, window, cx| {
        ws.open_paths_async(vec![other.join("notes.md")], window, cx);
    });
    cx.run_until_parked();
    harness.update_workspace(cx, |ws, window, cx| {
        let source = ws.active_focused_doc_id();
        let pane = ws.layout.focused_pane();
        let preview = source.and_then(|source| ws.markdown_preview_action(pane, source));
        if let Some(preview) = preview {
            ws.on_open_markdown_preview(&preview, window, cx);
        }
    });
    cx.run_until_parked();
    assert_eq!(previews(cx), (1, true));
    open(&first, cx);
    assert_eq!(previews(cx), (0, false));
    open(&other, cx);
    assert_eq!(previews(cx), (1, true));
}

/// A project comes back with the tab and the chat that were in front, however its path is written.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_project_comes_back_as_it_was_left(cx: &mut TestAppContext) {
    let harness = Harness::boot("focus_back", OpenFile::MainAndLong, cx);
    let others = add_projects(&harness, 1, cx);
    let (first, ..) = shown(&harness, cx);
    let other = others.first().cloned().unwrap_or_default();
    let in_front = |cx: &TestAppContext| {
        harness.read_workspace(cx, |ws, cx| {
            let tab = ws.active_focused_doc_id();
            let tab =
                tab.and_then(|id| Some(ws.tabs.document(id)?.path()?.file_name()?.to_owned()));
            (tab, ws.chat().agent_state(cx).active_chat_id.clone())
        })
    };
    harness.update_workspace(cx, |ws, window, cx| {
        let panel = ws.agent_panel.clone();
        panel.update(cx, |panel, cx| {
            panel.add_idle_chats_for_perf(3, cx);
            // Empty chats go with their project.
            panel.add_replies_to_chats_for_perf(1, cx);
        });
        // Neither the last tab nor the last chat.
        ws.open_paths_async(vec![first.join("src/main.rs")], window, cx);
        let chats = ws.chat().agent_runtime(cx).map(|project| {
            let chats = project.visible_chats(&ws.chat().agent_state(cx).profiles);
            chats.map(|chat| chat.chat_id.clone()).collect::<Vec<_>>()
        });
        let chat = chats.and_then(|chats| chats.first().cloned());
        ws.open_chat_of(&first, &chat.unwrap_or_default(), window, cx);
    });
    cx.run_until_parked();
    let left = in_front(cx);
    assert_eq!(left.0.as_deref(), Some("main.rs".as_ref()));
    assert!(left.1.is_some());

    harness.update_workspace(cx, |ws, window, cx| ws.focus_project(&other, window, cx));
    cx.run_until_parked();
    assert_ne!(in_front(cx), left);
    open_overview(&harness, cx);
    let detour = other.join("..").join(first.file_name().unwrap_or_default());
    harness.update_workspace(cx, |ws, window, cx| ws.focus_project(&detour, window, cx));
    cx.run_until_parked();
    assert_eq!(in_front(cx), left);
    assert_eq!(shown(&harness, cx), (first, false, false, true));
}

// Not recorded in `perf-baseline-windows.json` yet: record it there with
// `./scripts/perf-check.sh --update`, then drop this `cfg`.
#[cfg(not(target_os = "windows"))]
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn switching_between_agent_and_editor(cx: &mut TestAppContext) {
    let harness = Harness::boot("switch_view", OpenFile::Main, cx);
    let counts = harness.measure(cx, |cx, window| {
        for _ in 0..10 {
            cx.simulate_keystrokes(window, "secondary-i");
            cx.run_until_parked();
        }
    });
    check("switch_view", &counts);
}

// Not recorded in `perf-baseline-windows.json` yet: record it there with
// `./scripts/perf-check.sh --update`, then drop this `cfg`.
#[cfg(not(target_os = "windows"))]
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn switching_projects(cx: &mut TestAppContext) {
    let harness = Harness::boot("switch_project", OpenFile::Main, cx);
    let others = add_projects(&harness, 1, cx);
    let (first, ..) = shown(&harness, cx);
    let counts = harness.measure(cx, |cx, _| {
        for project in others.iter().chain([&first]) {
            harness.update_workspace(cx, |ws, window, cx| ws.focus_project(project, window, cx));
            cx.run_until_parked();
        }
    });
    check("switch_project", &counts);
}

/// Only the list is drawn for its scroll, not the conversation or the editor beside it. Coming back
/// from a project shows the same part of it.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_the_overview(cx: &mut TestAppContext) {
    let harness = Harness::boot("scroll_overview", OpenFile::Main, cx);
    add_projects(&harness, 100, cx);
    open_overview(&harness, cx);
    let mut view = VisualTestContext::from_window(harness.window, cx);
    view.run_until_parked();
    let Some(bounds) = view.debug_bounds("overview") else {
        assert!(view.debug_bounds("overview").is_some(), "no overview");
        return;
    };
    let counts = harness.measure(cx, |cx, window| {
        for _ in 0..50 {
            let mut view = VisualTestContext::from_window(window, cx);
            view.simulate_event(swipe(bounds.center(), 12.0));
        }
    });
    let offset = |cx: &TestAppContext| {
        harness.read_workspace(cx, |ws, cx| ws.navigation.overview.read(cx).scroll_top())
    };
    let scrolled = offset(cx);
    assert!(scrolled < -100.0, "the list moved: {scrolled}");
    open_overview(&harness, cx);
    open_overview(&harness, cx);
    assert!((offset(cx) - scrolled).abs() < 1.0);
    // Not recorded in `perf-baseline-windows.json` yet, like the two above.
    if cfg!(not(target_os = "windows")) {
        check("scroll_overview", &counts);
    }
}
