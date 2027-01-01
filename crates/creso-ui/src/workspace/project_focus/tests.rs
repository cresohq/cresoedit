use std::path::{Path, PathBuf};

use creso_core::{WindowSession, WindowView};

use super::{Start, start, still_wanted};

#[test]
fn a_window_begins_with_what_it_showed() {
    let session = |view, overview| WindowSession {
        project_path: Some(PathBuf::from("/work/shop")),
        view,
        overview,
        ..WindowSession::default()
    };
    let agent = Some(WindowView::Agent);
    let editor = Some(WindowView::Editor);
    for (name, session, prefers_agent, expected) in [
        (
            "before the update, editor",
            session(None, false),
            false,
            (false, false),
        ),
        (
            "before the update, agent",
            session(None, false),
            true,
            (true, false),
        ),
        ("agent", session(agent, false), false, (true, false)),
        ("editor", session(editor, false), true, (false, false)),
        ("the overview", session(agent, true), false, (true, true)),
    ] {
        let (agent, overview) = expected;
        assert_eq!(
            start(Some(&session), prefers_agent, true),
            Start { agent, overview },
            "{name}"
        );
    }
}

#[test]
fn a_window_without_a_project_begins_with_all_projects_if_there_are_any() {
    let empty = WindowSession::default();
    for session in [None, Some(&empty)] {
        for has_saved_projects in [false, true] {
            let start = start(session, false, has_saved_projects);
            assert_eq!(start.overview, has_saved_projects);
            assert!(!start.agent);
        }
    }
}

#[test]
fn tabs_of_a_project_that_was_left_are_late() {
    let (shop, site) = (Path::new("/work/shop"), Path::new("/work/site"));
    let there = Path::new("computer://a1/work/shop");
    for (loaded_for, shown, expected) in [
        (Some(shop), Some(shop), true),
        (Some(shop), Some(site), false),
        (Some(shop), Some(there), false),
        (Some(shop), None, false),
        (None, Some(shop), true),
        (None, None, true),
        (None, Some(there), false),
    ] {
        assert_eq!(
            still_wanted(loaded_for, shown),
            expected,
            "{loaded_for:?} in {shown:?}"
        );
    }
}
