use std::error::Error;
use std::fs;

use super::{FsSnapshot, restore_snapshot, snapshot_entry};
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
