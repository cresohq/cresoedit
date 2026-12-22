//! Tests for [`super`]: path guards, text reads, and restore writes.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use super::{DiskText, check_protected, checked_path, read_text, relative_key, write_content};

#[test]
fn normalizes_keys_inside_the_project_only() {
    let root = Path::new(if cfg!(windows) { "C:/repo" } else { "/repo" });
    assert_eq!(
        relative_key(&[root], &root.join("src/a.rs")).as_deref(),
        Some("src/a.rs")
    );
    assert_eq!(
        relative_key(&[root], Path::new("./src/a.rs")).as_deref(),
        Some("src/a.rs")
    );
    assert_eq!(relative_key(&[root], Path::new("/other/a.rs")), None);
    assert_eq!(relative_key(&[root], Path::new("../a.rs")), None);
    assert_eq!(relative_key(&[root], root), None);
}

#[test]
fn reads_text_and_rejects_binary_or_large_files() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let text = dir.path().join("a.txt");
    let binary = dir.path().join("b.bin");
    fs::write(&text, "hello\n")?;
    fs::write(&binary, [0u8, 1, 2])?;
    assert_eq!(read_text(&text, 100), DiskText::Text("hello\n".into()));
    assert_eq!(read_text(&text, 3), DiskText::Untrackable);
    assert_eq!(read_text(&binary, 100), DiskText::Untrackable);
    assert_eq!(read_text(&dir.path().join("none"), 100), DiskText::Missing);
    assert_eq!(read_text(dir.path(), 100), DiskText::Untrackable);
    Ok(())
}

#[test]
fn writes_atomically_and_guards_paths() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let target = checked_path(&root, "new/dir/file.txt")?;
    write_content(&target, Some("x\n"))?;
    assert_eq!(fs::read_to_string(&target)?, "x\n");
    check_protected(&target, &BTreeSet::new())?;
    assert!(check_protected(&target, &BTreeSet::from([target.clone()])).is_err());
    write_content(&target, None)?;
    assert!(!target.exists());
    assert!(checked_path(&root, "../escape").is_err());
    assert!(checked_path(&root, ".git/config").is_err());
    assert!(checked_path(&root, "node_modules/x.js").is_err());
    Ok(())
}

#[test]
fn writes_a_file_whose_name_is_near_the_length_limit() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let name = format!("{}.txt", "n".repeat(246));
    assert_eq!(name.len(), 250);
    let target = dir.path().join(&name);
    write_content(&target, Some("new\n"))?;
    write_content(&target, Some("again\n"))?;
    assert_eq!(fs::read_to_string(&target)?, "again\n");
    let names = fs::read_dir(dir.path())?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<io::Result<Vec<_>>>()?;
    assert_eq!(names, [std::ffi::OsString::from(name)]);
    Ok(())
}

#[cfg(unix)]
#[test]
fn restoring_keeps_extended_attributes_and_permissions() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir()?;
    let target = dir.path().join("tagged.sh");
    fs::write(&target, "old\n")?;
    fs::set_permissions(&target, fs::Permissions::from_mode(0o750))?;
    let name = "user.creso.test";
    let xattrs = xattr::set(&target, name, b"Red").is_ok();

    write_content(&target, Some("restored\n"))?;

    assert_eq!(fs::read_to_string(&target)?, "restored\n");
    assert_eq!(fs::metadata(&target)?.permissions().mode() & 0o7777, 0o750);
    if xattrs {
        assert_eq!(xattr::get(&target, name)?, Some(b"Red".to_vec()));
    }
    Ok(())
}

#[test]
fn restoring_keeps_other_hard_links() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let target = dir.path().join("a.txt");
    let other = dir.path().join("b.txt");
    fs::write(&target, "old\n")?;
    fs::hard_link(&target, &other)?;

    write_content(&target, Some("restored\n"))?;

    assert_eq!(fs::read_to_string(&other)?, "restored\n");
    #[cfg(unix)]
    assert_eq!(
        std::os::unix::fs::MetadataExt::nlink(&fs::metadata(&target)?),
        2
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn restoring_replaces_a_read_only_file_and_keeps_it_read_only() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir()?;
    let target = dir.path().join("locked.txt");
    fs::write(&target, "old\n")?;
    fs::set_permissions(&target, fs::Permissions::from_mode(0o444))?;

    write_content(&target, Some("restored\n"))?;

    assert_eq!(fs::read_to_string(&target)?, "restored\n");
    assert_eq!(fs::metadata(&target)?.permissions().mode() & 0o7777, 0o444);
    Ok(())
}
