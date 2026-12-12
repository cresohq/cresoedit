//! Unix tests: permissions, symlinks, hard links, read-only files, owner, and extended
//! attributes.

use std::error::Error;
use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::Path;

use tempfile::tempdir;

use super::temp_siblings;
use crate::{
    CoreError, DocumentTextSnapshot, LineEnding, ReadOnlyPolicy, TextEncoding, atomic_write,
    atomic_write_with,
};

fn mode(path: &Path) -> Result<u32, Box<dyn Error>> {
    Ok(fs::metadata(path)?.permissions().mode() & 0o7777)
}

#[test]
fn saving_keeps_the_permission_bits() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let script = dir.path().join("run.sh");
    fs::write(&script, "#!/bin/sh\n")?;
    fs::set_permissions(&script, Permissions::from_mode(0o755))?;
    let secret = dir.path().join("secret.txt");
    fs::write(&secret, "a")?;
    fs::set_permissions(&secret, Permissions::from_mode(0o600))?;

    DocumentTextSnapshot::from_normalized("#!/bin/sh\necho hi\n").save_to(
        &script,
        LineEnding::Lf,
        TextEncoding::Utf8,
        ReadOnlyPolicy::Refuse,
    )?;
    atomic_write(&secret, b"b")?;

    assert_eq!(mode(&script)?, 0o755);
    assert_eq!(fs::read_to_string(&script)?, "#!/bin/sh\necho hi\n");
    assert_eq!(mode(&secret)?, 0o600);
    Ok(())
}

#[test]
fn a_new_file_gets_the_default_permissions() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let reference = dir.path().join("reference.txt");
    fs::File::create(&reference)?;
    let path = dir.path().join("new.txt");

    atomic_write(&path, b"fresh")?;

    assert_eq!(fs::read_to_string(&path)?, "fresh");
    assert_eq!(mode(&path)?, mode(&reference)?);
    Ok(())
}

/// Saves `content` to `path` and returns the permission bits the temporary file had while it
/// was being written.
fn temp_mode_during_save(path: &Path, content: &[u8]) -> Result<u32, Box<dyn Error>> {
    let dir = path.parent().ok_or("no parent")?;
    let mut seen = None;
    atomic_write_with(path, |file| {
        std::io::Write::write_all(file, content)?;
        std::io::Write::flush(file)?;
        let names = temp_siblings(dir).map_err(|err| std::io::Error::other(err.to_string()))?;
        let [name] = names.as_slice() else {
            return Err(std::io::Error::other(format!("temp files: {names:?}")));
        };
        seen = Some(fs::metadata(dir.join(name))?.permissions().mode() & 0o7777);
        Ok(())
    })?;
    Ok(seen.ok_or("write did not run")?)
}

#[test]
fn a_private_file_is_never_readable_by_others_while_it_is_saved() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let secret = dir.path().join(".env");
    fs::write(&secret, "TOKEN=old")?;
    fs::set_permissions(&secret, Permissions::from_mode(0o600))?;
    let shared = dir.path().join("shared.txt");
    fs::write(&shared, "old")?;
    fs::set_permissions(&shared, Permissions::from_mode(0o644))?;

    assert_eq!(temp_mode_during_save(&secret, b"TOKEN=new")?, 0o600);
    assert_eq!(temp_mode_during_save(&shared, b"new")?, 0o600);

    assert_eq!(fs::read_to_string(&secret)?, "TOKEN=new");
    assert_eq!(mode(&secret)?, 0o600);
    assert_eq!(mode(&shared)?, 0o644);
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_new_file_is_never_more_readable_while_saved_than_afterwards() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let reference = tempdir()?;
    let default_file = reference.path().join("default.txt");
    fs::File::create(&default_file)?;
    let path = dir.path().join("new.txt");

    let during = temp_mode_during_save(&path, b"fresh")?;

    assert_eq!(during, mode(&default_file)?);
    assert_eq!(mode(&path)?, during);
    assert_eq!(fs::read_to_string(&path)?, "fresh");
    Ok(())
}

#[test]
fn a_symlink_at_the_temp_path_is_neither_followed_nor_replaced() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let victim = dir.path().join("victim.txt");
    fs::write(&victim, "untouched")?;
    let planted = dir.path().join(".creso-tmp-0");
    symlink(&victim, &planted)?;

    for existing in [false, true] {
        let (file, path) = super::super::create_temp_named(dir.path(), existing, |attempt| {
            format!(".creso-tmp-{attempt}")
        })?;
        drop(file);
        assert_eq!(path, dir.path().join(".creso-tmp-1"));
        fs::remove_file(&path)?;
    }

    assert!(fs::symlink_metadata(&planted)?.file_type().is_symlink());
    assert_eq!(fs::read_to_string(&victim)?, "untouched");
    Ok(())
}

#[test]
fn saving_through_a_symlink_replaces_the_target() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let real_dir = dir.path().join("real");
    fs::create_dir(&real_dir)?;
    let target = real_dir.join("tool.sh");
    fs::write(&target, "old")?;
    fs::set_permissions(&target, Permissions::from_mode(0o750))?;
    let link = dir.path().join("tool-link.sh");
    symlink("real/tool.sh", &link)?;

    atomic_write(&link, b"new")?;

    assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
    assert_eq!(fs::read_link(&link)?, Path::new("real/tool.sh"));
    assert_eq!(fs::read_to_string(&target)?, "new");
    assert_eq!(mode(&target)?, 0o750);
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    assert_eq!(temp_siblings(&real_dir)?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_dangling_symlink_is_an_error_and_replaces_nothing() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let link = dir.path().join("broken.txt");
    symlink("missing.txt", &link)?;

    let result = atomic_write(&link, b"data");

    let Err(CoreError::DanglingSymlink { link: reported, .. }) = result else {
        return Err(format!("expected a dangling-symlink error, got {result:?}").into());
    };
    assert_eq!(reported, link);
    assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
    assert!(!dir.path().join("missing.txt").exists());
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    Ok(())
}

#[test]
fn failed_write_through_a_symlink_keeps_target_and_mode() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let target = dir.path().join("target.sh");
    fs::write(&target, "original")?;
    fs::set_permissions(&target, Permissions::from_mode(0o755))?;
    let link = dir.path().join("link.sh");
    symlink(&target, &link)?;

    let result = atomic_write_with(&link, |_| Err(std::io::Error::other("boom")));

    assert!(result.is_err());
    assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
    assert_eq!(fs::read_to_string(&target)?, "original");
    assert_eq!(mode(&target)?, 0o755);
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    Ok(())
}

/// Whether this process may write to files without write permission (root): then a read-only
/// file is writable and the read-only tests have nothing to check.
fn ignores_permissions(path: &Path) -> bool {
    fs::OpenOptions::new().write(true).open(path).is_ok()
}

#[test]
fn a_hard_linked_file_keeps_both_links_on_the_new_content() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::MetadataExt as _;

    let dir = tempdir()?;
    let path = dir.path().join("a.txt");
    fs::write(&path, "old")?;
    let other = dir.path().join("hard.txt");
    fs::hard_link(&path, &other)?;
    let inode = fs::metadata(&path)?.ino();

    atomic_write(&path, b"new content")?;
    atomic_write(&path, b"short")?;

    assert_eq!(fs::read_to_string(&path)?, "short");
    assert_eq!(fs::read_to_string(&other)?, "short");
    assert_eq!(fs::metadata(&path)?.ino(), inode);
    assert_eq!(fs::metadata(&path)?.nlink(), 2);
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_read_only_file_is_refused_and_left_alone() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("locked.txt");
    fs::write(&path, "original")?;
    fs::set_permissions(&path, Permissions::from_mode(0o444))?;
    if ignores_permissions(&path) {
        return Ok(());
    }
    let link = dir.path().join("link.txt");
    symlink(&path, &link)?;

    let result = atomic_write(&path, b"new");
    let through_link = DocumentTextSnapshot::from_normalized("new").save_to(
        &link,
        LineEnding::Lf,
        TextEncoding::Utf8,
        ReadOnlyPolicy::Refuse,
    );

    let Err(CoreError::ReadOnly { path: reported }) = result else {
        return Err(format!("expected a read-only error, got {result:?}").into());
    };
    assert_eq!(reported, path);
    let Err(CoreError::ReadOnly { path: reported }) = through_link else {
        return Err(format!("expected a read-only error, got {through_link:?}").into());
    };
    assert_eq!(reported, link);
    assert_eq!(fs::read_to_string(&path)?, "original");
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_confirmed_overwrite_replaces_a_read_only_file_and_keeps_it_read_only()
-> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("locked.txt");
    fs::write(&path, "original")?;
    fs::set_permissions(&path, Permissions::from_mode(0o444))?;

    crate::atomic_write_with_policy(&path, ReadOnlyPolicy::Overwrite, |file| {
        std::io::Write::write_all(file, b"replaced")
    })?;

    assert_eq!(fs::read_to_string(&path)?, "replaced");
    assert_eq!(mode(&path)?, 0o444);
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    Ok(())
}

#[test]
fn saving_keeps_extended_attributes() -> Result<(), Box<dyn Error>> {
    // Finder tags on macOS; the `user.` namespace is the one any user may write on Linux.
    let name = if cfg!(target_os = "macos") {
        "com.apple.metadata:_kMDItemUserTags"
    } else {
        "user.creso.tag"
    };
    let dir = tempdir()?;
    let path = dir.path().join("tagged.txt");
    fs::write(&path, "old")?;
    if xattr::set(&path, name, b"Red\n6").is_err() {
        // The file system does not store extended attributes.
        return Ok(());
    }

    atomic_write(&path, b"new")?;

    assert_eq!(fs::read_to_string(&path)?, "new");
    assert_eq!(xattr::get(&path, name)?, Some(b"Red\n6".to_vec()));
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    Ok(())
}

#[test]
fn saving_keeps_a_group_other_than_the_default() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::{MetadataExt as _, chown};

    let dir = tempdir()?;
    let path = dir.path().join("shared.txt");
    fs::write(&path, "old")?;
    let default_gid = fs::metadata(&path)?.gid();
    // Any other group this user belongs to.
    let output = std::process::Command::new("id").arg("-G").output()?;
    let other = String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .filter_map(|gid| gid.parse::<u32>().ok())
        .find(|gid| *gid != default_gid && chown(&path, None, Some(*gid)).is_ok());
    let Some(gid) = other else {
        return Ok(());
    };

    atomic_write(&path, b"new")?;

    assert_eq!(fs::read_to_string(&path)?, "new");
    assert_eq!(fs::metadata(&path)?.gid(), gid);
    Ok(())
}

#[test]
fn a_replaced_file_is_a_new_file_when_nothing_needs_keeping() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::MetadataExt as _;

    let dir = tempdir()?;
    let path = dir.path().join("plain.txt");
    fs::write(&path, "old")?;
    let inode = fs::metadata(&path)?.ino();

    atomic_write(&path, b"new")?;

    assert_eq!(fs::read_to_string(&path)?, "new");
    assert_ne!(
        fs::metadata(&path)?.ino(),
        inode,
        "saved by rename, not in place"
    );
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn a_locked_file_is_refused_even_when_overwriting() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("locked.txt");
    fs::write(&path, "original")?;
    let lock = |flag: &str| {
        std::process::Command::new("chflags")
            .arg(flag)
            .arg(&path)
            .status()
    };
    if !lock("uchg")?.success() {
        return Ok(());
    }

    let result = crate::atomic_write_with_policy(&path, ReadOnlyPolicy::Overwrite, |file| {
        std::io::Write::write_all(file, b"replaced")
    });
    lock("nouchg")?;

    let Err(CoreError::Locked { path: reported }) = result else {
        return Err(format!("expected a locked error, got {result:?}").into());
    };
    assert_eq!(reported, path);
    assert_eq!(fs::read_to_string(&path)?, "original");
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    Ok(())
}
