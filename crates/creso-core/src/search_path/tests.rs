use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::{HOME_BIN_DIRS, OS_BIN_DIRS, SYSTEM_BIN_DIRS, enriched_dirs_from};

fn join(dirs: &[&str]) -> Result<OsString, Box<dyn Error>> {
    Ok(env::join_paths(dirs)?)
}

fn paths(dirs: &[&str]) -> Vec<PathBuf> {
    dirs.iter().map(PathBuf::from).collect()
}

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

#[test]
fn install_folders_already_on_path_keep_the_users_position() -> Result<(), Box<dyn Error>> {
    let existing = join(&["/usr/bin", "/opt/homebrew/bin"])?;
    let dirs = enriched_dirs_from(Some(&existing), None, |_| true);
    assert_eq!(dirs.first(), Some(&PathBuf::from("/usr/bin")));
    assert_eq!(dirs.get(1), Some(&PathBuf::from("/opt/homebrew/bin")));
    let homebrew = dirs
        .iter()
        .filter(|dir| *dir == Path::new("/opt/homebrew/bin"))
        .count();
    assert_eq!(homebrew, 1);
    Ok(())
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

#[test]
fn empty_relative_and_duplicate_entries_are_dropped() -> Result<(), Box<dyn Error>> {
    let existing = join(&["", ".", "node_modules/.bin", "/usr/bin", "/usr/bin"])?;
    let dirs = enriched_dirs_from(Some(&existing), None, |_| false);
    assert_eq!(dirs, paths(&["/usr/bin"]));
    Ok(())
}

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
