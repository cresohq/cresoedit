use std::path::PathBuf;

use super::{LaunchTargets, Step, plan};

fn targets(dirs: &[&str], files: &[&str]) -> LaunchTargets {
    LaunchTargets {
        dirs: paths(dirs),
        files: paths(files),
    }
}

fn paths(list: &[&str]) -> Vec<PathBuf> {
    list.iter().map(PathBuf::from).collect()
}

fn windows(roots: &[Option<&str>]) -> Vec<Option<PathBuf>> {
    roots.iter().map(|root| root.map(PathBuf::from)).collect()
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
