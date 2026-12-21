//! Tests for [`super::atomic_write_with_policy`] and its helpers.

use std::error::Error;
use std::fs;
use std::path::Path;

use tempfile::tempdir;

use super::{
    ATOMIC_SAVE_TEMP_MARKER, Commit, atomic_write, atomic_write_with, create_temp_named, sync_dir,
    temp_file_name,
};
use crate::CoreError;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

/// Names of leftover `.creso-tmp-` siblings in `dir`.
pub(in crate::document) fn temp_siblings(dir: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.contains(ATOMIC_SAVE_TEMP_MARKER) {
            names.push(name);
        }
    }
    Ok(names)
}

#[test]
fn failed_write_leaves_the_original_and_no_temp_file() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("keep.txt");
    fs::write(&path, "original")?;

    let result = atomic_write_with(&path, |file| {
        std::io::Write::write_all(file, b"partial")?;
        Err(std::io::Error::other("disk full"))
    });

    assert!(matches!(result, Err(CoreError::Io(_))));
    assert_eq!(fs::read_to_string(&path)?, "original");
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_temp_file_left_by_an_interrupted_save_is_skipped_not_reused() -> Result<(), Box<dyn Error>> {
    // A crash between writing and renaming leaves a temporary file. The next save must not
    // open it (it may be someone's planted file) and must not fail because of it.
    let dir = tempdir()?;
    let name = |attempt: u32| format!("{ATOMIC_SAVE_TEMP_MARKER}fixed-{attempt}");
    fs::write(dir.path().join(name(0)), "left by a crash")?;
    let (_file, path) = create_temp_named(dir.path(), true, name)?;
    assert_eq!(path, dir.path().join(name(1)));
    assert_eq!(
        fs::read_to_string(dir.path().join(name(0)))?,
        "left by a crash"
    );

    let target = dir.path().join("doc.txt");
    fs::write(&target, "before")?;
    atomic_write(&target, b"after")?;
    assert_eq!(fs::read_to_string(&target)?, "after");
    Ok(())
}

#[test]
fn the_temp_name_is_short_and_independent_of_the_target() {
    let name = temp_file_name(0);
    assert!(name.starts_with(ATOMIC_SAVE_TEMP_MARKER), "{name}");
    assert!(name.len() <= 64, "{name}");
    assert_ne!(temp_file_name(0), temp_file_name(1));
}

#[test]
fn a_file_with_a_250_byte_name_can_be_saved() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let name = format!("{}.txt", "n".repeat(246));
    assert_eq!(name.len(), 250);
    let path = dir.path().join(&name);
    fs::write(&path, "old")?;

    atomic_write(&path, b"new")?;
    atomic_write(
        &dir.path().join(format!("{}.md", "m".repeat(247))),
        b"fresh",
    )?;

    assert_eq!(fs::read_to_string(&path)?, "new");
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_relative_path_without_directory_saves_in_the_working_directory() {
    assert_eq!(super::parent_dir(Path::new("notes.txt")), Path::new("."));
    assert_eq!(super::parent_dir(Path::new("a/notes.txt")), Path::new("a"));
}

#[test]
fn the_parent_directory_can_be_synced() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    sync_dir(dir.path())?;
    Ok(())
}

#[test]
fn other_hard_links_are_written_in_place_when_the_file_is_writable() {
    let mut adopted = false;
    assert_eq!(
        Commit::plan(true, 2, || {
            adopted = true;
            true
        }),
        Commit::InPlace
    );
    assert!(!adopted, "metadata is not copied for an in-place write");
}

#[test]
fn metadata_the_new_file_cannot_keep_means_writing_in_place() {
    assert_eq!(Commit::plan(true, 1, || true), Commit::Replace);
    assert_eq!(Commit::plan(true, 1, || false), Commit::InPlace);
}

#[test]
fn a_read_only_file_is_replaced_with_its_metadata_copied_as_far_as_possible() {
    for links in [1, 3] {
        let mut adopted = false;
        let commit = Commit::plan(false, links, || {
            adopted = true;
            false
        });
        assert_eq!(commit, Commit::Replace);
        assert!(adopted);
    }
}
