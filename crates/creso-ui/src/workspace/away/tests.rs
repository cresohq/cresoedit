use std::path::{Path, PathBuf};

use creso_core::WindowSession;

use super::{project_name, project_of};

#[test]
fn a_saved_window_knows_whether_its_project_is_on_another_computer() {
    let session = |project: Option<&str>| WindowSession {
        project_path: project.map(PathBuf::from),
        ..WindowSession::default()
    };
    let away = "computer://a1/home/me/app";
    for (project, expected) in [
        (None, None),
        (Some("/home/me/app"), None),
        (Some("ssh://host/home/me/app"), None),
        (Some(away), Some(PathBuf::from(away))),
    ] {
        assert_eq!(project_of(Some(&session(project))), expected, "{project:?}");
    }
    assert_eq!(project_of(None), None);
}

#[test]
fn a_project_is_named_like_its_folder_until_its_computer_tells() {
    for (path, name) in [
        ("computer://a1/home/me/app", "app"),
        ("computer://a1/home/me/app/", "app"),
        (r"computer://a1/C:\Users\me\Shop", "Shop"),
    ] {
        assert_eq!(project_name(Path::new(path), None), name, "{path}");
    }
}
