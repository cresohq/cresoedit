use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::{HOME_BIN_DIRS, SYSTEM_BIN_DIRS, enriched_dirs_from};

fn join(dirs: &[&str]) -> Result<OsString, Box<dyn Error>> {
    Ok(env::join_paths(paths(dirs))?)
}

fn paths(dirs: &[&str]) -> Vec<PathBuf> {
    dirs.iter()
        .map(|path| {
            if cfg!(windows) && path.starts_with('/') {
                PathBuf::from(format!("C:{path}"))
            } else {
                PathBuf::from(path)
            }
        })
        .collect()
}

/// Homebrew's folder where it is an install folder: everywhere but on Windows.
fn homebrew() -> Option<PathBuf> {
    SYSTEM_BIN_DIRS
        .contains(&"/opt/homebrew/bin")
        .then(|| PathBuf::from("/opt/homebrew/bin"))
}

#[test]
fn user_path_entries_stay_first_and_in_order() -> Result<(), Box<dyn Error>> {
    let existing = join(&["/nix/profile/bin", "/home/me/.mise/shims", "/usr/bin"])?;
    let home = if cfg!(windows) {
        "C:/home/me"
    } else {
        "/home/me"
    };
    let dirs = enriched_dirs_from(Some(&existing), Some(Path::new(home)), |dir| {
        dir == Path::new(home).join(".local/bin") || dir == Path::new("/opt/homebrew/bin")
    });
    assert_eq!(
        dirs,
        paths(&[
            "/nix/profile/bin",
            "/home/me/.mise/shims",
            "/usr/bin",
            "/home/me/.local/bin",
        ])
        .into_iter()
        .chain(homebrew())
        .collect::<Vec<_>>()
    );
    Ok(())
}

#[test]
fn install_folders_already_on_path_keep_the_users_position() -> Result<(), Box<dyn Error>> {
    let home = if cfg!(windows) {
        "C:/home/me"
    } else {
        "/home/me"
    };
    let install = Path::new(home).join(".cargo/bin");
    let existing = join(&["/usr/bin", "/home/me/.cargo/bin"])?;
    let dirs = enriched_dirs_from(Some(&existing), Some(Path::new(home)), |_| true);
    assert_eq!(dirs.first(), paths(&["/usr/bin"]).first());
    assert_eq!(dirs.get(1), Some(&install));
    let count = dirs.iter().filter(|dir| **dir == install).count();
    assert_eq!(count, 1);
    Ok(())
}

#[test]
fn missing_install_folders_are_not_added() {
    let dirs = enriched_dirs_from(None, Some(Path::new("/home/me")), |_| false);
    assert_eq!(dirs, Vec::<PathBuf>::new());
}

#[test]
fn every_existing_install_folder_is_appended_in_order() {
    let home = Path::new("/home/me");
    let dirs = enriched_dirs_from(None, Some(home), |_| true);
    let expected: Vec<PathBuf> = HOME_BIN_DIRS
        .map(|rel| home.join(rel))
        .into_iter()
        .chain(SYSTEM_BIN_DIRS.map(PathBuf::from))
        .collect();
    assert_eq!(dirs, expected);
}

#[test]
fn empty_relative_and_duplicate_entries_are_dropped() -> Result<(), Box<dyn Error>> {
    let existing = join(&["", ".", "node_modules/.bin", "/usr/bin", "/usr/bin"])?;
    let dirs = enriched_dirs_from(Some(&existing), None, |_| false);
    assert_eq!(dirs, paths(&["/usr/bin"]));
    Ok(())
}

#[test]
fn bare_finder_path_gains_the_install_folders() -> Result<(), Box<dyn Error>> {
    let existing = join(&["/usr/bin", "/bin", "/usr/sbin", "/sbin"])?;
    let home = if cfg!(windows) {
        "C:/Users/me"
    } else {
        "/Users/me"
    };
    let dirs = enriched_dirs_from(Some(&existing), Some(Path::new(home)), |dir| {
        dir == Path::new("/opt/homebrew/bin") || dir == Path::new(home).join(".cargo/bin")
    });
    assert_eq!(
        dirs,
        paths(&[
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
            "/Users/me/.cargo/bin",
        ])
        .into_iter()
        .chain(homebrew())
        .collect::<Vec<_>>()
    );
    Ok(())
}
