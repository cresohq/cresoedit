use std::path::PathBuf;

use super::{
    FirstWindow, FrontWindow, LaunchTargets, OpenWindow, Step, first_window, plan,
    unreadable_notice,
};

fn targets(dirs: &[&str], files: &[&str]) -> LaunchTargets {
    LaunchTargets {
        dirs: paths(dirs),
        files: paths(files),
        new_files: Vec::new(),
        unreadable: Vec::new(),
    }
}

fn paths(list: &[&str]) -> Vec<PathBuf> {
    list.iter().map(PathBuf::from).collect()
}

/// Open windows with these project roots. A window without a project is empty.
fn windows(roots: &[Option<&str>]) -> Vec<OpenWindow> {
    roots
        .iter()
        .map(|root| OpenWindow {
            root: root.map(PathBuf::from),
            has_tabs: root.is_some(),
            takes_files: true,
        })
        .collect()
}

#[test]
fn a_launch_without_paths_brings_the_active_window_to_the_front() {
    let open = windows(&[Some("/a"), Some("/b")]);
    assert_eq!(plan(&targets(&[], &[]), &open, Some(1)), [Step::Focus(1)]);
    assert_eq!(plan(&targets(&[], &[]), &open, None), [Step::Focus(0)]);
    // A stale position falls back to the first window.
    assert_eq!(plan(&targets(&[], &[]), &open, Some(7)), [Step::Focus(0)]);
    assert_eq!(
        plan(&targets(&[], &[]), &[], None),
        [Step::NewWindow {
            project: None,
            files: Vec::new()
        }]
    );
}

#[test]
fn a_folder_goes_to_its_window_then_a_free_window_then_a_new_one() {
    let open = windows(&[Some("/a"), None]);
    assert_eq!(
        plan(&targets(&["/a"], &[]), &open, Some(1)),
        [Step::Focus(0)]
    );
    assert_eq!(
        plan(&targets(&["/c"], &[]), &open, Some(0)),
        [
            Step::OpenProject {
                window: 1,
                dir: PathBuf::from("/c"),
                files: Vec::new()
            },
            Step::Focus(1)
        ]
    );
    assert_eq!(
        plan(&targets(&["/c", "/d"], &[]), &open, Some(0)),
        [
            Step::OpenProject {
                window: 1,
                dir: PathBuf::from("/c"),
                files: Vec::new()
            },
            Step::NewWindow {
                project: Some(PathBuf::from("/d")),
                files: Vec::new()
            },
        ]
    );
}

#[test]
fn files_open_in_the_innermost_project_that_contains_them() {
    let open = windows(&[Some("/a"), Some("/a/nested"), Some("/b")]);
    assert_eq!(
        plan(
            &targets(&[], &["/a/x.rs", "/a/nested/y.rs", "/a/z.rs"]),
            &open,
            Some(2)
        ),
        [
            Step::OpenFiles {
                window: 0,
                files: paths(&["/a/x.rs", "/a/z.rs"])
            },
            Step::OpenFiles {
                window: 1,
                files: paths(&["/a/nested/y.rs"])
            },
            Step::Focus(0)
        ]
    );
    // `/ab` is not inside `/a`.
    assert_eq!(
        plan(&targets(&[], &["/ab/x.rs"]), &open, Some(2)),
        [
            Step::OpenFiles {
                window: 2,
                files: paths(&["/ab/x.rs"])
            },
            Step::Focus(2)
        ]
    );
}

#[test]
fn files_outside_every_project_open_in_the_active_window() {
    let open = windows(&[Some("/a"), None]);
    for (active, window) in [(Some(1), 1), (Some(0), 0), (None, 0)] {
        assert_eq!(
            plan(&targets(&[], &["/tmp/note.txt"]), &open, active),
            [
                Step::OpenFiles {
                    window,
                    files: paths(&["/tmp/note.txt"])
                },
                Step::Focus(window)
            ]
        );
    }
    assert_eq!(
        plan(&targets(&[], &["/tmp/note.txt"]), &[], None),
        [Step::NewWindow {
            project: None,
            files: paths(&["/tmp/note.txt"])
        }]
    );
}

#[test]
fn files_of_a_folder_opened_by_the_same_launch_become_its_tabs() {
    // The folder takes the free window; its file must not be opened before the project replaces
    // the window's tabs.
    assert_eq!(
        plan(
            &targets(&["/p"], &["/p/src/main.rs"]),
            &windows(&[None]),
            Some(0)
        ),
        [
            Step::OpenProject {
                window: 0,
                dir: PathBuf::from("/p"),
                files: paths(&["/p/src/main.rs"])
            },
            Step::Focus(0)
        ]
    );
    assert_eq!(
        plan(
            &targets(&["/p"], &["/p/src/main.rs", "/q/other.rs"]),
            &windows(&[Some("/q")]),
            Some(0)
        ),
        [
            Step::OpenFiles {
                window: 0,
                files: paths(&["/q/other.rs"])
            },
            Step::NewWindow {
                project: Some(PathBuf::from("/p")),
                files: paths(&["/p/src/main.rs"])
            },
            Step::Focus(0)
        ]
    );
}

#[test]
fn a_folder_does_not_replace_the_tabs_of_a_window_without_a_project() {
    // The window shows loose files, perhaps with edits that are not saved.
    let notes = [OpenWindow {
        root: None,
        has_tabs: true,
        takes_files: true,
    }];
    assert_eq!(
        plan(&targets(&["/p"], &[]), &notes, Some(0)),
        [Step::NewWindow {
            project: Some(PathBuf::from("/p")),
            files: Vec::new()
        }]
    );
    // A loose file still joins the loose files of that window.
    assert_eq!(
        plan(&targets(&["/p"], &["/tmp/note.txt"]), &notes, Some(0)),
        [
            Step::OpenFiles {
                window: 0,
                files: paths(&["/tmp/note.txt"])
            },
            Step::NewWindow {
                project: Some(PathBuf::from("/p")),
                files: Vec::new()
            },
            Step::Focus(0)
        ]
    );
}

#[test]
fn paths_that_cannot_be_opened_are_named() {
    assert_eq!(unreadable_notice(&[]), None);
    assert_eq!(
        unreadable_notice(&paths(&["/p/TODO.md"])).as_deref(),
        Some("Cannot open /p/TODO.md: it does not exist or cannot be read")
    );
    assert_eq!(
        unreadable_notice(&paths(&["/p/a", "/p/b", "/p/c"])).as_deref(),
        Some("Cannot open /p/a and 2 more: they do not exist or cannot be read")
    );
}

fn targets_with_unreadable(dirs: &[&str], files: &[&str], unreadable: &[&str]) -> LaunchTargets {
    LaunchTargets {
        dirs: paths(dirs),
        files: paths(files),
        new_files: Vec::new(),
        unreadable: paths(unreadable),
    }
}

/// Runs `plan` against synthetic window IDs `0..open.len()` (new windows get `open.len()..`) and
/// returns the planned steps along with the window ID that receives any unreadable-path notice.
fn resolve_notice_target(
    request: &LaunchTargets,
    open: &[OpenWindow],
    active: Option<usize>,
) -> (Vec<Step>, Option<usize>) {
    let pre_launch: Vec<usize> = (0..open.len()).collect();
    let mut tracked = pre_launch.clone();
    let mut next_id = open.len();
    let mut front = FrontWindow::from_open(&pre_launch, active, |&id| id);
    let steps = plan(request, open, active);

    for step in &steps {
        match step {
            Step::OpenFiles { .. } | Step::OpenProject { .. } => {}
            Step::NewWindow { .. } => {
                let id = next_id;
                next_id += 1;
                tracked.push(id);
                front.opened(id);
            }
            Step::Focus(window) => {
                if let Some(&id) = pre_launch.get(*window) {
                    front.focused(id);
                }
            }
        }
    }

    let notice_window = front.resolve(&tracked, |&id| id).copied();
    (steps, notice_window)
}

#[test]
fn mixed_launch_reports_unreadable_paths_in_newly_opened_window() {
    let request = targets_with_unreadable(&["/b"], &[], &["/no-such-dir/bad.txt"]);
    let open = windows(&[Some("/a")]);

    let (steps, notice_window) = resolve_notice_target(&request, &open, Some(0));

    assert_eq!(
        steps,
        [Step::NewWindow {
            project: Some(PathBuf::from("/b")),
            files: Vec::new(),
        }]
    );
    assert_eq!(
        unreadable_notice(&request.unreadable).as_deref(),
        Some("Cannot open /no-such-dir/bad.txt: it does not exist or cannot be read")
    );
    // The new `/b` window (id 1) came to the front; the notice must not go to old window 0.
    assert_eq!(notice_window, Some(1));
}

#[test]
fn launch_without_existing_windows_reports_unreadable_paths_in_new_window() {
    let unreadable_only = targets_with_unreadable(&[], &[], &["/no-such-dir/bad.txt"]);
    let (steps, notice_window) = resolve_notice_target(&unreadable_only, &[], None);

    assert_eq!(
        steps,
        [Step::NewWindow {
            project: None,
            files: Vec::new(),
        }]
    );
    assert_eq!(notice_window, Some(0));

    let mixed = targets_with_unreadable(&["/b"], &[], &["/no-such-dir/bad.txt"]);
    let (steps, notice_window) = resolve_notice_target(&mixed, &[], None);

    assert_eq!(
        steps,
        [Step::NewWindow {
            project: Some(PathBuf::from("/b")),
            files: Vec::new(),
        }]
    );
    assert_eq!(notice_window, Some(0));
}

#[test]
fn notice_follows_later_focus_after_new_window() {
    let request = targets_with_unreadable(
        &["/p"],
        &["/p/src/main.rs", "/q/other.rs"],
        &["/no-such-dir/bad.txt"],
    );
    let open = windows(&[Some("/q")]);

    let (steps, notice_window) = resolve_notice_target(&request, &open, Some(0));

    assert_eq!(
        steps,
        [
            Step::OpenFiles {
                window: 0,
                files: paths(&["/q/other.rs"]),
            },
            Step::NewWindow {
                project: Some(PathBuf::from("/p")),
                files: paths(&["/p/src/main.rs"]),
            },
            Step::Focus(0),
        ]
    );
    // `Step::Focus(0)` ran after `Step::NewWindow`, so existing window 0 is back in front.
    assert_eq!(notice_window, Some(0));
}

#[test]
fn notice_goes_to_last_opened_new_window_when_multiple_open() {
    let request = targets_with_unreadable(&["/b", "/c"], &[], &["/no-such-dir/bad.txt"]);
    let open = windows(&[Some("/a")]);

    let (_, notice_window) = resolve_notice_target(&request, &open, Some(0));

    assert_eq!(notice_window, Some(2));
}

#[test]
fn notice_falls_back_when_new_window_fails_or_front_closes() {
    let open_ids = [10usize, 20];
    // Opening a new window fails: keep the pre-launch active window.
    let front = FrontWindow::from_open(&open_ids, Some(1), |&id| id);
    assert_eq!(front.resolve(&open_ids, |&id| id), Some(&20));

    // A newly opened window closes before notice delivery: fall back to a live window.
    let mut front = FrontWindow::from_open(&open_ids, Some(0), |&id| id);
    front.opened(30);
    assert_eq!(front.resolve(&open_ids, |&id| id), Some(&10));

    // No windows existed and none opened: there is no window to receive the notice.
    let empty: [usize; 0] = [];
    let front = FrontWindow::from_open(&empty, None, |&id| id);
    assert_eq!(front.resolve(&empty, |&id| id), None);
}

#[test]
fn a_start_without_saved_windows_leaves_its_window_to_a_launch_with_paths() {
    assert_eq!(first_window(0, true, false), FirstWindow::FromLaunch);
    assert_eq!(first_window(0, false, false), FirstWindow::Fallback);
    assert_eq!(first_window(2, true, false), FirstWindow::Restored);
    assert_eq!(first_window(1, false, true), FirstWindow::Restored);
}

#[test]
fn unsaved_tabs_without_a_project_keep_the_empty_window_of_a_start() {
    // They come back in the empty window; the launch's folder opens next to it.
    assert_eq!(first_window(0, true, true), FirstWindow::Fallback);
    assert_eq!(first_window(0, false, true), FirstWindow::Fallback);
}

#[test]
fn a_launch_into_no_windows_opens_one_window_with_the_folder_and_its_files() {
    // `cresoedit <project> <project>/README.md` on a first start: one window, the file in front.
    assert_eq!(
        plan(&targets(&["/p"], &["/p/README.md"]), &[], None),
        [Step::NewWindow {
            project: Some(PathBuf::from("/p")),
            files: paths(&["/p/README.md"])
        }]
    );
    // Files outside a folder share one new window without a project.
    assert_eq!(
        plan(&targets(&[], &["/a.txt", "/b.txt"]), &[], None),
        [Step::NewWindow {
            project: None,
            files: paths(&["/a.txt", "/b.txt"])
        }]
    );
}

#[test]
fn a_file_never_opens_in_a_window_of_another_computer() {
    let away = OpenWindow {
        takes_files: false,
        ..windows(&[Some("computer://a1/home/me/app")]).remove(0)
    };
    let file = targets(&[], &["/notes.txt"]);
    assert_eq!(
        plan(&file, std::slice::from_ref(&away), Some(0)),
        [Step::NewWindow {
            project: None,
            files: vec![PathBuf::from("/notes.txt")],
        }]
    );
    let own = windows(&[None]).remove(0);
    assert_eq!(
        plan(&file, &[away, own], Some(0)),
        [
            Step::OpenFiles {
                window: 1,
                files: vec![PathBuf::from("/notes.txt")],
            },
            Step::Focus(1),
        ]
    );
}
