use std::path::Path;

use super::{normalize, project_folder_name};

/// The names of saved folders: another name would lose the environments and Pilot runs that
/// are already on disk.
#[test]
fn project_folder_names_stay_the_same_and_are_unique() {
    let name = |path: &str| project_folder_name(Path::new(path));
    assert_eq!(name("/work/my app"), "my_app-3612d0c85bfa");
    assert_ne!(name("/work/my app"), name("/other/my app"));
    assert_ne!(name("/work/my app"), name("/work/my_app"));
    assert_eq!(name("/"), "-8a5edab28263");
    let long = name(&format!("/work/{}", "ä".repeat(60)));
    assert_eq!(long.len(), 40 + 1 + 12);
    assert!(long.starts_with(&"_".repeat(40)), "{long}");
}

#[test]
fn paths_are_resolved_by_name() {
    for (path, resolved) in [
        ("/a/./b/../c", "/a/c"),
        ("/../../a", "/a"),
        ("/a/b/", "/a/b"),
        ("a/../b", "b"),
        ("/", "/"),
    ] {
        assert_eq!(normalize(Path::new(path)), Path::new(resolved), "{path}");
    }
}
