use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use creso_projects::delete_entries_with_snapshots;

use super::{
    CopyAction, SidebarCopyOutcome, delete_entries_batch, duplicate_entries_batch,
    import_entries_batch,
};

fn entry_names(dir: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut names = fs::read_dir(dir)?
        .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
        .collect::<Result<Vec<_>, _>>()?;
    names.sort();
    Ok(names)
}

/// Undoes a recorded creation the way the Explorer's Undo does.
fn undo_created(created: &[PathBuf], root: &Path) -> Result<(), Box<dyn Error>> {
    delete_entries_with_snapshots(created, root)?;
    Ok(())
}

#[test]
fn partial_duplicate_keeps_the_copies_made_before_the_error() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("project");
    fs::create_dir_all(&root)?;
    let first = root.join("a.txt");
    let third = root.join("c.txt");
    let outside = dir.path().join("outside.txt");
    fs::write(&first, "first")?;
    fs::write(&third, "third")?;
    fs::write(&outside, "cannot duplicate outside the root")?;

    let missing = root.join("missing.txt");
    let outcome = duplicate_entries_batch(vec![missing, first, outside, third], &root);
    let copy = root.canonicalize()?.join("a copy.txt");
    assert_eq!(outcome.created, std::slice::from_ref(&copy));
    assert!(outcome.error.is_some());
    assert_eq!(fs::read_to_string(&copy)?, "first");
    assert_eq!(entry_names(&root)?, ["a copy.txt", "a.txt", "c.txt"]);
    let message = outcome.message(CopyAction::Duplicate);
    assert!(
        matches!(&message, Err(text) if text.starts_with("Duplicated 1 item before an error: "))
    );

    undo_created(&outcome.created, &root)?;
    assert_eq!(entry_names(&root)?, ["a.txt", "c.txt"]);
    Ok(())
}

#[test]
fn partial_import_keeps_the_copies_made_before_the_error() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("project");
    let external = dir.path().join("external");
    fs::create_dir_all(&root)?;
    fs::create_dir_all(&external)?;
    let first = external.join("a.txt");
    let third = external.join("c.txt");
    fs::write(&first, "first")?;
    fs::write(&third, "third")?;

    // Importing the project root into itself fails after `a.txt` was copied.
    let outcome = import_entries_batch(vec![first, root.clone(), third], &root, &root);
    let copy = root.canonicalize()?.join("a.txt");
    assert_eq!(outcome.created, std::slice::from_ref(&copy));
    assert!(outcome.error.is_some());
    assert_eq!(fs::read_to_string(&copy)?, "first");
    assert_eq!(entry_names(&root)?, ["a.txt"]);
    let message = outcome.message(CopyAction::Import);
    assert!(matches!(&message, Err(text) if text.starts_with("Imported 1 item before an error: ")));

    undo_created(&outcome.created, &root)?;
    assert_eq!(entry_names(&root)?, Vec::<String>::new());
    Ok(())
}

/// The reproduction from the issue: a readable and an unreadable file, copied in that order.
#[cfg(unix)]
#[test]
fn unreadable_second_file_keeps_the_first_copy_for_undo() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("project");
    let external = dir.path().join("external");
    fs::create_dir_all(&root)?;
    fs::create_dir_all(&external)?;
    let readable = root.join("a.txt");
    let locked = root.join("z.txt");
    let external_readable = external.join("a.txt");
    let external_locked = external.join("z.txt");
    for path in [&readable, &locked, &external_readable, &external_locked] {
        fs::write(path, "data")?;
    }
    for path in [&locked, &external_locked] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o000))?;
    }
    if fs::File::open(&locked).is_ok() {
        // Running as root: permissions do not stop the copy.
        return Ok(());
    }

    let duplicated = duplicate_entries_batch(vec![readable, locked.clone()], &root);
    let imports = root.join("imports");
    fs::create_dir(&imports)?;
    let imported = import_entries_batch(
        vec![external_readable, external_locked.clone()],
        &imports,
        &root,
    );
    for path in [&locked, &external_locked] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o644))?;
    }

    let canonical_root = root.canonicalize()?;
    assert_eq!(duplicated.created, [canonical_root.join("a copy.txt")]);
    assert!(duplicated.error.is_some());
    assert_eq!(imported.created, [canonical_root.join("imports/a.txt")]);
    assert!(imported.error.is_some());
    assert_eq!(
        entry_names(&root)?,
        ["a copy.txt", "a.txt", "imports", "z.txt"]
    );
    assert_eq!(entry_names(&imports)?, ["a.txt"]);

    undo_created(&duplicated.created, &root)?;
    undo_created(&imported.created, &root)?;
    assert_eq!(entry_names(&root)?, ["a.txt", "imports", "z.txt"]);
    assert_eq!(entry_names(&imports)?, Vec::<String>::new());
    Ok(())
}

/// Its tab must close and the other entries must come back with Undo.
#[cfg(unix)]
#[test]
fn a_deleted_file_without_a_snapshot_is_still_reported() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let locked = root.join("a.txt");
    let readable = root.join("b.txt");
    fs::write(&locked, "data")?;
    fs::write(&readable, "data")?;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000))?;
    if fs::File::open(&locked).is_ok() {
        // Running as root: permissions do not stop the snapshot.
        return Ok(());
    }

    let outcome = delete_entries_batch(vec![locked.clone(), readable.clone()], &root);
    assert!(outcome.error.is_none());
    assert_eq!(outcome.deleted_paths, [locked, readable]);
    assert_eq!(outcome.snapshots.len(), 1);
    assert_eq!(entry_names(&root)?, Vec::<String>::new());
    for snapshot in &outcome.snapshots {
        creso_projects::restore_snapshot(snapshot, &root)?;
    }
    assert_eq!(entry_names(&root)?, ["b.txt"]);
    Ok(())
}

#[test]
fn copy_messages_cover_success_and_total_failure() {
    let mut outcome = SidebarCopyOutcome {
        created: vec![PathBuf::from("/p/a"), PathBuf::from("/p/b")],
        error: None,
    };
    assert_eq!(
        outcome.message(CopyAction::Duplicate),
        Ok(String::from("Duplicated 2 items"))
    );
    outcome.created.truncate(1);
    assert_eq!(
        outcome.message(CopyAction::Import),
        Ok(String::from("Imported 1 item"))
    );
    outcome.created.clear();
    outcome.error = Some(creso_projects::ProjectError::InvalidDirectory(
        PathBuf::from("/p"),
    ));
    let message = outcome.message(CopyAction::Duplicate);
    assert!(matches!(&message, Err(text) if text.starts_with("Duplicate failed: ")));
}
