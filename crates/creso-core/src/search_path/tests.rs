use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::{HOME_BIN_DIRS, OS_BIN_DIRS, SYSTEM_BIN_DIRS, enriched_dirs_from, with_later_dirs};
#[cfg(unix)]
use super::{command, find_executable};

fn join(dirs: &[&str]) -> Result<OsString, Box<dyn Error>> {
    Ok(env::join_paths(dirs)?)
}

fn paths(dirs: &[&str]) -> Vec<PathBuf> {
    dirs.iter().map(PathBuf::from).collect()
}

#[cfg(not(windows))]
#[test]
fn user_path_entries_stay_first_and_in_order() -> Result<(), Box<dyn Error>> {
    let existing = join(&["/nix/profile/bin", "/home/me/.mise/shims", "/usr/bin"])?;
    let dirs = enriched_dirs_from(Some(&existing), Some(Path::new("/home/me")), |dir| {
        dir == Path::new("/home/me/.local/bin") || dir == Path::new("/opt/homebrew/bin")
    });
    assert_eq!(
        dirs,
        paths(&[
            "/nix/profile/bin",
            "/home/me/.mise/shims",
            "/home/me/.local/bin",
            "/opt/homebrew/bin",
            "/usr/bin",
        ])
    );
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn install_folders_already_on_path_keep_the_users_position() -> Result<(), Box<dyn Error>> {
    let existing = join(&["/usr/bin", "/opt/homebrew/bin"])?;
    let dirs = enriched_dirs_from(Some(&existing), None, |dir| {
        dir == Path::new("/opt/homebrew/bin") || dir == Path::new("/usr/local/bin")
    });
    assert_eq!(
        dirs,
        paths(&["/usr/local/bin", "/usr/bin", "/opt/homebrew/bin"])
    );
    Ok(())
}

#[test]
fn folders_added_to_the_path_later_come_last_and_once() {
    let dirs = with_later_dirs(paths(&["/a", "/b"]), paths(&["/c", "/a", "/c"]));
    assert_eq!(dirs, paths(&["/a", "/b", "/c"]));
}

#[test]
fn missing_install_folders_are_not_added() {
    let dirs = enriched_dirs_from(None, Some(Path::new("/home/me")), |_| false);
    assert_eq!(dirs, Vec::<PathBuf>::new());
}

#[test]
fn every_existing_install_folder_is_added_in_order() {
    let home = Path::new("/home/me");
    let dirs = enriched_dirs_from(None, Some(home), |_| true);
    let expected: Vec<PathBuf> = HOME_BIN_DIRS
        .map(|rel| home.join(rel))
        .into_iter()
        .chain(SYSTEM_BIN_DIRS.map(PathBuf::from))
        .chain(OS_BIN_DIRS.map(PathBuf::from))
        .collect();
    assert_eq!(dirs, expected);
}

#[cfg(not(windows))]
#[test]
fn empty_relative_and_duplicate_entries_are_dropped() -> Result<(), Box<dyn Error>> {
    let existing = join(&["", ".", "node_modules/.bin", "/usr/bin", "/usr/bin"])?;
    let dirs = enriched_dirs_from(Some(&existing), None, |_| false);
    assert_eq!(dirs, paths(&["/usr/bin"]));
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn bare_finder_path_gains_the_install_folders_in_front() -> Result<(), Box<dyn Error>> {
    let existing = join(&["/usr/bin", "/bin", "/usr/sbin", "/sbin"])?;
    let dirs = enriched_dirs_from(Some(&existing), Some(Path::new("/Users/me")), |dir| {
        dir == Path::new("/opt/homebrew/bin") || dir == Path::new("/Users/me/.cargo/bin")
    });
    assert_eq!(
        dirs,
        paths(&[
            "/Users/me/.cargo/bin",
            "/opt/homebrew/bin",
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
        ])
    );
    Ok(())
}

/// Windows lists its own folders first and has no Unix ones: install folders go to the end.
#[cfg(windows)]
#[test]
fn windows_install_folders_come_last() -> Result<(), Box<dyn Error>> {
    let existing = join(&[
        "",
        "relative",
        r"C:\Windows\System32",
        r"C:\Users\me\tools",
        r"C:\Users\me\tools",
    ])?;
    let home = Path::new(r"C:\Users\me");
    let dirs = enriched_dirs_from(Some(&existing), Some(home), |dir| {
        dir == home.join(".cargo/bin") || dir == Path::new("/usr/bin")
    });
    assert_eq!(
        dirs,
        paths(&[
            r"C:\Windows\System32",
            r"C:\Users\me\tools",
            r"C:\Users\me\.cargo/bin",
        ])
    );
    Ok(())
}

/// Programs started by name are looked up as in a shell, but without a `fork` of the app.
#[cfg(unix)]
#[test]
fn programs_resolve_to_the_first_executable() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt as _;

    let temp = tempfile::tempdir()?;
    let dir = |name: &str| temp.path().join(name);
    for (name, mode) in [("text", 0o644), ("first", 0o755), ("second", 0o755)] {
        std::fs::create_dir(dir(name))?;
        let file = dir(name).join("tool");
        std::fs::write(&file, "#!/bin/sh\n")?;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode))?;
    }
    std::fs::create_dir_all(dir("folder").join("tool"))?;
    let dirs = ["missing", "folder", "text", "first", "second"].map(dir);
    assert_eq!(
        find_executable("tool", &dirs),
        Some(dir("first").join("tool"))
    );
    assert_eq!(find_executable("other", &dirs), None);

    assert!(Path::new(command("sh").get_program()).is_absolute());
    assert_eq!(command("no-such-tool").get_program(), "no-such-tool");
    Ok(())
}
