use std::path::{Path, PathBuf};

use super::resolve_in_project;

#[test]
fn relative_and_inner_absolute_paths_resolve_inside_the_project() {
    let root = Path::new("/work/app");
    assert_eq!(
        resolve_in_project(root, "data/a.browse"),
        Some(PathBuf::from("/work/app/data/a.browse"))
    );
    assert_eq!(
        resolve_in_project(root, "/work/app/a.browse"),
        Some(PathBuf::from("/work/app/a.browse"))
    );
}

#[test]
fn ssh_paths_resolve_inside_the_same_host_and_folder() {
    let root = Path::new("ssh://box/home/me/app");
    let file = PathBuf::from("ssh://box/home/me/app/src/main.rs");
    assert_eq!(
        resolve_in_project(root, "ssh://box/home/me/app/src/main.rs"),
        Some(file.clone())
    );
    assert_eq!(resolve_in_project(root, "src/main.rs"), Some(file));
    assert_eq!(resolve_in_project(root, "ssh://other/home/me/app/a"), None);
    assert_eq!(resolve_in_project(root, "ssh://box/home/me/a"), None);
    assert_eq!(resolve_in_project(Path::new("/work"), "ssh://box/a"), None);
}

#[test]
fn paths_that_leave_the_project_are_refused() {
    let root = Path::new("/work/app");
    assert_eq!(resolve_in_project(root, "../secret"), None);
    assert_eq!(resolve_in_project(root, "a/../../secret"), None);
    assert_eq!(resolve_in_project(root, "/etc/passwd"), None);
    assert_eq!(resolve_in_project(root, "/work/app2/a"), None);
}
