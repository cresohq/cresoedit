use std::path::{Path, PathBuf};

use super::Build;

fn at(path: &str) -> PathBuf {
    PathBuf::from(path)
}

/// The folders of a release build are where users have their chats: they never change.
#[test]
fn each_kind_of_build_has_its_own_folder_in_the_same_place() {
    for (build, own, config, expected) in [
        // Linux: `$XDG_DATA_HOME`, `$XDG_STATE_HOME`.
        (
            Build::Release,
            Some(at("/d")),
            Some(at("/c")),
            "/d/cresoedit",
        ),
        (
            Build::Debug,
            Some(at("/d")),
            Some(at("/c")),
            "/d/cresoedit-dev",
        ),
        // macOS and Windows: next to the settings.
        (Build::Release, None, Some(at("/c")), "/c/cresoedit"),
        (Build::Debug, None, Some(at("/c")), "/c/cresoedit-dev"),
        (Build::Release, None, None, "./cresoedit"),
        (Build::Debug, None, None, "./cresoedit-dev"),
    ] {
        let case = format!("{build:?} {own:?} {config:?}");
        assert_eq!(build.dir(own, config), Path::new(expected), "{case}");
    }
}

#[test]
fn each_kind_of_build_has_its_own_instance_lock() {
    for (build, runtime, state, expected) in [
        (Build::Release, Some("/r"), "/s/cresoedit", "/r/cresoedit"),
        (
            Build::Debug,
            Some("/r"),
            "/s/cresoedit-dev",
            "/r/cresoedit-dev",
        ),
        (Build::Release, None, "/s/cresoedit", "/s/cresoedit/run"),
        (
            Build::Debug,
            None,
            "/s/cresoedit-dev",
            "/s/cresoedit-dev/run",
        ),
    ] {
        let dir = build.runtime_dir(runtime.map(Path::new), Path::new(state));
        assert_eq!(dir, Path::new(expected), "{build:?} {runtime:?}");
    }
}

#[test]
fn socket_folders_stay_short_and_apart() {
    let long = |len: usize| Some(PathBuf::from(format!("/{}", "r".repeat(len - 1))));
    let name = "creso-mcp-1000";
    for (build, runtime, expected) in [
        (Build::Release, Some(at("/r")), "/r/creso-mcp-1000"),
        (Build::Debug, Some(at("/r")), "/r/creso-mcp-1000-dev"),
        (Build::Release, None, "/tmp/creso-mcp-1000"),
        (Build::Debug, None, "/tmp/creso-mcp-1000-dev"),
        (Build::Release, long(73), "/tmp/creso-mcp-1000"),
        (Build::Debug, long(69), "/tmp/creso-mcp-1000-dev"),
    ] {
        let case = format!("{build:?} {runtime:?}");
        assert_eq!(
            build.socket_dir(runtime, name),
            Path::new(expected),
            "{case}"
        );
    }
    // The longest folder that is still used gives both builds equally long paths.
    let length = |build: Build, len| build.socket_dir(long(len), name).as_os_str().len();
    assert_eq!(length(Build::Release, 72), length(Build::Debug, 68));
    assert_eq!(length(Build::Release, 72), 72 + 1 + name.len());
}

/// Tests are a debug build: nothing they write may land in the folders of the installed app.
#[cfg(debug_assertions)]
#[test]
fn this_build_stays_out_of_the_folders_of_the_installed_app() {
    use crate::paths;

    let own = |dir: &Path| dir.ends_with("cresoedit-dev");
    assert!(own(&paths::app_data_dir()));
    assert!(own(&paths::app_state_dir()));
    assert!(paths::app_cache_dir().is_none_or(|dir| own(&dir)));
    assert!(
        paths::runtime_dir()
            .components()
            .any(|part| part.as_os_str() == "cresoedit-dev")
    );
    for path in [
        paths::session_path(),
        paths::pilot_dir(),
        paths::remote_devices_path(),
        paths::logs_dir(),
    ] {
        assert!(
            path.starts_with(paths::app_state_dir()),
            "{}",
            path.display()
        );
    }
    assert!(paths::addons_dir().starts_with(paths::app_data_dir()));
    // Settings are shared.
    assert!(paths::app_support_dir().ends_with("cresoedit"));
}

/// The XDG split: settings, data, and state live in three different base directories.
#[cfg(target_os = "linux")]
#[test]
fn linux_keeps_data_and_state_out_of_the_config_directory() {
    use crate::paths;

    let parent = |dir: PathBuf| dir.parent().map(Path::to_path_buf);
    assert_eq!(parent(paths::app_support_dir()), dirs::config_dir());
    assert_eq!(parent(paths::app_data_dir()), dirs::data_dir());
    assert_eq!(parent(paths::app_state_dir()), dirs::state_dir());
}
