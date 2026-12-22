use std::error::Error;
use std::fs;
use std::path::PathBuf;

use super::{
    FsSnapshot, capture_entry, delete_entries_with_snapshots, outermost_paths, restore_snapshot,
    snapshot_entry,
};
use crate::ProjectError;
use crate::error::SnapshotLimit;
#[cfg(unix)]
use crate::tree::delete_entry;

#[test]
fn snapshot_captures_permissions_of_files_and_directories() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("repo");
    fs::create_dir_all(root.join("dir"))?;
    fs::write(root.join("dir/file.txt"), "x")?;

    let snap = snapshot_entry(&root.join("dir"), &root)?.ok_or("expected snapshot")?;
    let FsSnapshot::Dir {
        children,
        permissions,
        ..
    } = &snap
    else {
        return Err("expected a directory snapshot".into());
    };
    assert_eq!(
        permissions.as_ref(),
        Some(&fs::metadata(root.join("dir"))?.permissions())
    );
    let Some(FsSnapshot::File { permissions, .. }) = children.first() else {
        return Err("expected a file snapshot".into());
    };
    assert_eq!(
        permissions.as_ref(),
        Some(&fs::metadata(root.join("dir/file.txt"))?.permissions())
    );
    Ok(())
}

/// Regression test for #209: delete + undo turned an executable script into `0644`.
#[cfg(unix)]
#[test]
fn delete_and_undo_restore_unix_modes() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;

    let mode = |path: &std::path::Path| -> std::io::Result<u32> {
        Ok(fs::symlink_metadata(path)?.permissions().mode() & 0o7777)
    };
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("repo");
    let dir = root.join("scripts");
    let private = dir.join("private");
    let locked = dir.join("locked");
    fs::create_dir_all(&private)?;
    fs::create_dir_all(&locked)?;
    let script = dir.join("build.sh");
    let secret = private.join("token");
    let inside_locked = locked.join("readme.txt");
    fs::write(&script, "#!/bin/sh\necho hi\n")?;
    fs::write(&secret, "s3cret")?;
    fs::write(&inside_locked, "read only")?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600))?;
    fs::set_permissions(&private, fs::Permissions::from_mode(0o700))?;
    fs::set_permissions(&inside_locked, fs::Permissions::from_mode(0o444))?;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555))?;

    // Deleting and restoring a single executable file keeps its mode.
    let file_snap = snapshot_entry(&script, &root)?.ok_or("expected snapshot")?;
    delete_entry(&script, &root)?;
    restore_snapshot(&file_snap, &root)?;
    assert_eq!(mode(&script)?, 0o755);

    // Deleting and restoring the whole folder keeps every file and directory mode, including a
    // read-only directory whose children must be written before its mode is applied.
    let dir_snap = snapshot_entry(&dir, &root)?.ok_or("expected snapshot")?;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755))?;
    delete_entry(&dir, &root)?;
    assert!(!dir.exists());
    restore_snapshot(&dir_snap, &root)?;
    assert_eq!(mode(&script)?, 0o755);
    assert_eq!(mode(&secret)?, 0o600);
    assert_eq!(mode(&private)?, 0o700);
    assert_eq!(mode(&inside_locked)?, 0o444);
    assert_eq!(mode(&locked)?, 0o555);
    assert_eq!(fs::read_to_string(&inside_locked)?, "read only");

    // Let the temp dir clean up.
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

#[test]
fn snapshots_without_permissions_restore_with_default_modes() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("repo");
    fs::create_dir_all(&root)?;
    let canonical_root = root.canonicalize()?;
    let snap = FsSnapshot::Dir {
        path: canonical_root.join("plain"),
        children: vec![FsSnapshot::File {
            path: canonical_root.join("plain/a.txt"),
            bytes: b"a".to_vec(),
            permissions: None,
        }],
        permissions: None,
    };
    restore_snapshot(&snap, &root)?;
    assert_eq!(fs::read_to_string(root.join("plain/a.txt"))?, "a");
    Ok(())
}

fn oversize_file(path: &std::path::Path) -> Result<(), Box<dyn Error>> {
    // Sparse, so the test stays fast while the size check sees 17 MiB.
    fs::File::create(path)?.set_len(17 * 1024 * 1024)?;
    Ok(())
}

#[test]
fn undo_of_creation_keeps_everything_when_a_folder_is_too_large() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("repo");
    fs::create_dir_all(root.join("small"))?;
    fs::write(root.join("small/a.txt"), "a")?;
    fs::create_dir_all(root.join("big"))?;
    oversize_file(&root.join("big/huge.bin"))?;

    let paths = [root.join("big"), root.join("small")];
    let err = delete_entries_with_snapshots(&paths, &root)
        .err()
        .ok_or("expected the oversize folder to be refused")?;
    assert!(matches!(
        err,
        ProjectError::SnapshotUnavailable {
            reason: SnapshotLimit::TooLarge,
            ..
        }
    ));
    assert!(root.join("big/huge.bin").is_file());
    assert_eq!(fs::read_to_string(root.join("small/a.txt"))?, "a");
    Ok(())
}

#[test]
fn capture_entry_reports_why_an_entry_cannot_be_kept() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("repo");
    fs::create_dir_all(&root)?;
    oversize_file(&root.join("huge.bin"))?;

    assert!(capture_entry(&root.join("missing"), &root)?.is_none());
    assert!(snapshot_entry(&root.join("huge.bin"), &root)?.is_none());
    assert!(matches!(
        capture_entry(&root.join("huge.bin"), &root),
        Err(ProjectError::SnapshotUnavailable {
            reason: SnapshotLimit::TooLarge,
            ..
        })
    ));
    Ok(())
}

#[test]
fn undo_and_redo_of_creation_round_trip_nested_contents() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("repo");
    fs::create_dir_all(root.join("dir/inner"))?;
    fs::write(root.join("dir/inner/deep.txt"), "deep")?;
    fs::write(root.join("dir/top.txt"), "top")?;
    fs::write(root.join("file.txt"), "file")?;

    // A nested and a repeated path are covered by the folder's snapshot.
    let paths = [
        root.join("dir"),
        root.join("dir/top.txt"),
        root.join("file.txt"),
        root.join("dir"),
        root.join("gone.txt"),
    ];
    let snapshots = delete_entries_with_snapshots(&paths, &root)?;
    assert_eq!(snapshots.len(), 2);
    assert!(!root.join("dir").exists());
    assert!(!root.join("file.txt").exists());

    for snapshot in snapshots.iter().rev() {
        restore_snapshot(snapshot, &root)?;
    }
    assert_eq!(fs::read_to_string(root.join("dir/inner/deep.txt"))?, "deep");
    assert_eq!(fs::read_to_string(root.join("dir/top.txt"))?, "top");
    assert_eq!(fs::read_to_string(root.join("file.txt"))?, "file");
    Ok(())
}

#[test]
fn outermost_paths_drop_duplicates_and_nested_entries() {
    let paths = [
        PathBuf::from("/p/a/b"),
        PathBuf::from("/p/a"),
        PathBuf::from("/p/ab"),
        PathBuf::from("/p/a"),
    ];
    assert_eq!(
        outermost_paths(&paths),
        vec![&PathBuf::from("/p/a"), &PathBuf::from("/p/ab")]
    );
}

#[cfg(unix)]
#[test]
fn a_failed_removal_puts_back_what_was_already_removed() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir()?;
    let root = temp.path().join("repo");
    fs::create_dir_all(root.join("a"))?;
    fs::write(root.join("a/one.txt"), "one")?;
    fs::create_dir_all(root.join("b/locked"))?;
    fs::write(root.join("b/locked/inner.txt"), "inner")?;
    fs::write(root.join("b/loose.txt"), "loose")?;
    // A read-only folder cannot lose its entries, so removing `b` fails part way.
    fs::set_permissions(root.join("b/locked"), fs::Permissions::from_mode(0o555))?;

    // Removed in reverse order: `a` goes first, then removing `b` fails.
    let result = delete_entries_with_snapshots(&[root.join("b"), root.join("a")], &root);
    fs::set_permissions(root.join("b/locked"), fs::Permissions::from_mode(0o755))?;
    if result.is_ok() {
        // Running as root ignores the permission; nothing to check then.
        return Ok(());
    }
    assert_eq!(fs::read_to_string(root.join("a/one.txt"))?, "one");
    assert_eq!(
        fs::read_to_string(root.join("b/locked/inner.txt"))?,
        "inner"
    );
    assert_eq!(fs::read_to_string(root.join("b/loose.txt"))?, "loose");
    Ok(())
}
