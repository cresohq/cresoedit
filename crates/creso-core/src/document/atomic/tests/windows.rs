//! Windows saves: read-only attributes, files other programs hold open, attributes, junctions.

use std::error::Error;
use std::fs::{self, OpenOptions};
use std::os::windows::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Duration;

use tempfile::tempdir;

use super::super::{ReadOnlyPolicy, atomic_write, atomic_write_with_policy};
use super::temp_siblings;
use crate::CoreError;

const FILE_SHARE_READ: u32 = 0x1;
const FILE_SHARE_WRITE: u32 = 0x2;
const FILE_SHARE_DELETE: u32 = 0x4;
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;

fn write_policy(path: &Path, bytes: &[u8], policy: ReadOnlyPolicy) -> Result<(), CoreError> {
    atomic_write_with_policy(path, policy, |file| std::io::Write::write_all(file, bytes))
}

#[test]
fn a_read_only_file_is_refused_and_then_replaced_when_confirmed() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("nur lesen ü.txt");
    fs::write(&path, "alt\r\n")?;
    let mut perms = fs::metadata(&path)?.permissions();
    perms.set_readonly(true);
    fs::set_permissions(&path, perms)?;

    let refused = write_policy(&path, b"neu\r\n", ReadOnlyPolicy::Refuse);
    assert!(
        matches!(refused, Err(CoreError::ReadOnly { .. })),
        "{refused:?}"
    );
    assert_eq!(fs::read(&path)?, b"alt\r\n");

    write_policy(&path, b"neu\r\n", ReadOnlyPolicy::Overwrite)?;
    assert_eq!(fs::read(&path)?, b"neu\r\n");
    assert!(fs::metadata(&path)?.permissions().readonly());
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    Ok(())
}

/// Saves `path` while another handle holds it open with `share`, and returns the result.
fn save_while_held(path: &Path, share: u32) -> Result<Result<(), CoreError>, Box<dyn Error>> {
    let holder = OpenOptions::new().read(true).share_mode(share).open(path)?;
    let result = write_policy(path, b"changed", ReadOnlyPolicy::Refuse);
    drop(holder);
    Ok(result)
}

#[test]
fn a_file_another_program_holds_open_is_reported_as_locked_and_kept() -> Result<(), Box<dyn Error>>
{
    let dir = tempdir()?;
    let path = dir.path().join("in Benutzung ü.txt");
    for share in [0, FILE_SHARE_READ, FILE_SHARE_READ | FILE_SHARE_WRITE] {
        fs::write(&path, "original")?;
        let result = save_while_held(&path, share)?;
        assert!(
            matches!(&result, Err(CoreError::Locked { path: locked }) if *locked == path),
            "share {share:#x}: {result:?}"
        );
        assert_eq!(fs::read(&path)?, b"original");
        assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    }
    Ok(())
}

#[test]
fn a_file_held_only_for_a_moment_is_saved() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("Virenscan ü.txt");
    let linked = dir.path().join("zweiter Name.txt");
    // Replaced as a whole first, then written in place because of the second name.
    for hard_link in [false, true] {
        fs::write(&path, "original")?;
        if hard_link {
            fs::hard_link(&path, &linked)?;
        }
        let holder = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&path)?;
        let scan = thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            drop(holder);
        });
        let result = write_policy(&path, b"changed", ReadOnlyPolicy::Refuse);
        assert!(scan.join().is_ok());
        assert!(result.is_ok(), "hard link {hard_link}: {result:?}");
        assert_eq!(fs::read(&path)?, b"changed");
        assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    }
    assert_eq!(fs::read(&linked)?, b"changed");
    Ok(())
}

#[test]
fn a_held_read_only_file_keeps_its_attribute_when_the_overwrite_fails() -> Result<(), Box<dyn Error>>
{
    let dir = tempdir()?;
    let path = dir.path().join("gesperrt.txt");
    fs::write(&path, "original")?;
    let mut perms = fs::metadata(&path)?.permissions();
    perms.set_readonly(true);
    fs::set_permissions(&path, perms)?;
    let holder = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(&path)?;
    let result = write_policy(&path, b"changed", ReadOnlyPolicy::Overwrite);
    drop(holder);
    assert!(
        matches!(result, Err(CoreError::Locked { .. })),
        "{result:?}"
    );
    assert_eq!(fs::read(&path)?, b"original");
    assert!(fs::metadata(&path)?.permissions().readonly());
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_file_open_with_full_sharing_is_saved() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("geteilt.txt");
    fs::write(&path, "original")?;
    let holder = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(&path)?;
    let result = atomic_write(&path, b"changed");
    drop(holder);
    result?;
    assert_eq!(fs::read(&path)?, b"changed");
    Ok(())
}

#[test]
fn a_hidden_file_stays_hidden() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("versteckt.txt");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .attributes(FILE_ATTRIBUTE_HIDDEN)
        .open(&path)?;
    atomic_write(&path, b"changed")?;
    let attrs = fs::metadata(&path)?.file_attributes();
    assert_eq!(
        attrs & FILE_ATTRIBUTE_HIDDEN,
        FILE_ATTRIBUTE_HIDDEN,
        "attributes {attrs:#x}"
    );
    Ok(())
}

#[test]
fn a_file_inside_a_junction_is_saved_in_its_real_folder() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let real = dir.path().join("echter Ordner ü");
    fs::create_dir(&real)?;
    fs::write(real.join("a.txt"), "alt")?;
    let junction = dir.path().join("Verknüpfung");
    let made = Command::new("cmd")
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(&junction)
        .arg(&real)
        .output()?;
    assert!(made.status.success(), "{made:?}");
    atomic_write(&junction.join("a.txt"), b"neu")?;
    assert_eq!(fs::read(real.join("a.txt"))?, b"neu");
    assert_eq!(temp_siblings(&real)?, Vec::<String>::new());
    // The junction itself stays in place.
    assert!(fs::symlink_metadata(&junction)?.file_type().is_symlink());
    Ok(())
}

#[test]
fn a_file_deeper_than_max_path_is_saved() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let mut deep = dir.path().to_path_buf();
    while deep.as_os_str().len() < 300 {
        deep.push("ein ziemlich langer Ordnername ü");
    }
    fs::create_dir_all(&deep)?;
    let path = deep.join("datei.txt");
    fs::write(&path, "alt\r\n")?;
    atomic_write(&path, b"neu\r\n")?;
    assert_eq!(fs::read(&path)?, b"neu\r\n");
    assert_eq!(temp_siblings(&deep)?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_file_on_a_unc_path_is_saved() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let local = dir.path().join("unc ü.txt");
    fs::write(&local, "alt")?;
    let text = local.to_string_lossy();
    let Some((drive, rest)) = text.split_once(":\\") else {
        return Err("temp dir has no drive letter".into());
    };
    let unc = Path::new(r"\\localhost")
        .join(format!("{drive}$"))
        .join(rest);
    if fs::metadata(&unc).is_err() {
        // The administrative share is turned off on this machine: nothing to test.
        return Ok(());
    }
    atomic_write(&unc, b"neu")?;
    assert_eq!(fs::read(&local)?, b"neu");
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    Ok(())
}

/// Runs `icacls` with `args` and fails when it reports an error.
fn icacls(args: &[&std::ffi::OsStr]) -> Result<(), Box<dyn Error>> {
    let out = Command::new("icacls").args(args).output()?;
    if !out.status.success() {
        return Err(format!("icacls failed: {}", String::from_utf8_lossy(&out.stdout)).into());
    }
    Ok(())
}

#[test]
fn a_save_denied_by_permissions_is_not_reported_as_locked() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let folder = dir.path().join("geschützt ü");
    fs::create_dir(&folder)?;
    let path = folder.join("datei.txt");
    fs::write(&path, "original")?;
    let whoami = Command::new("whoami").output()?;
    let user = String::from_utf8(whoami.stdout)?.trim().to_owned();
    let deny_child = format!("{user}:(DC)");
    let deny_delete = format!("{user}:(D)");
    // Neither the file nor its folder lets this user delete (or replace) the file.
    icacls(&[folder.as_os_str(), "/deny".as_ref(), deny_child.as_ref()])?;
    icacls(&[path.as_os_str(), "/deny".as_ref(), deny_delete.as_ref()])?;
    let result = write_policy(&path, b"changed", ReadOnlyPolicy::Refuse);
    let restored_file = icacls(&[path.as_os_str(), "/remove:d".as_ref(), user.as_ref()]);
    let restored_folder = icacls(&[folder.as_os_str(), "/remove:d".as_ref(), user.as_ref()]);
    restored_file?;
    restored_folder?;
    assert!(
        matches!(&result, Err(CoreError::Io(err)) if err.kind() == std::io::ErrorKind::PermissionDenied),
        "{result:?}"
    );
    assert_eq!(fs::read(&path)?, b"original");
    assert_eq!(temp_siblings(&folder)?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_hard_linked_file_keeps_both_links_on_the_new_content() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("verknüpft ü.txt");
    fs::write(&path, "old\r\n")?;
    let other = dir.path().join("andere ö.txt");
    fs::hard_link(&path, &other)?;
    let links = |path: &Path| -> std::io::Result<u64> {
        Ok(winapi_util::file::information(&fs::File::open(path)?)?.number_of_links())
    };

    atomic_write(&path, b"new content\r\n")?;
    atomic_write(&path, b"short")?;

    assert_eq!(fs::read_to_string(&path)?, "short");
    assert_eq!(fs::read_to_string(&other)?, "short");
    assert_eq!(links(&path)?, 2);
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_read_only_hard_linked_file_is_replaced_and_its_other_link_keeps_the_old_content()
-> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("nur lesen.txt");
    fs::write(&path, "old")?;
    let other = dir.path().join("andere.txt");
    fs::hard_link(&path, &other)?;
    let mut perms = fs::metadata(&path)?.permissions();
    perms.set_readonly(true);
    fs::set_permissions(&path, perms)?;

    write_policy(&path, b"new", ReadOnlyPolicy::Overwrite)?;

    assert_eq!(fs::read_to_string(&path)?, "new");
    assert!(fs::metadata(&path)?.permissions().readonly());
    assert_eq!(fs::read_to_string(&other)?, "old");
    // The other link shares the old file's attributes; clear them so the folder can be removed.
    let mut writable = fs::metadata(&other)?.permissions();
    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "Windows test: clears only the read-only attribute"
    )]
    writable.set_readonly(false);
    fs::set_permissions(&other, writable.clone())?;
    fs::set_permissions(&path, writable)?;
    Ok(())
}

/// The access list as `icacls` prints it, without the path.
fn access_list(path: &Path) -> Result<String, Box<dyn Error>> {
    let output = Command::new("icacls").arg(path).output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let shown = path.display().to_string();
    Ok(text
        .lines()
        .take_while(|line| !line.trim().is_empty())
        .map(|line| line.replace(&shown, "").trim().to_owned())
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Saves a file that has its own access list (no inherited entries), a named stream, and an
/// old creation time, and checks that all of it is still there.
fn save_keeps_metadata(read_only: bool) -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("privat ü.txt");
    let stream = dir.path().join("privat ü.txt:Zone.Identifier");
    fs::write(&path, "original")?;
    fs::write(&stream, "ZoneId=3")?;
    let whoami = Command::new("whoami").output()?;
    let user = String::from_utf8(whoami.stdout)?.trim().to_owned();
    let grant = format!("{user}:(F)");
    icacls(&[
        path.as_os_str(),
        "/inheritance:r".as_ref(),
        "/grant:r".as_ref(),
        grant.as_ref(),
    ])?;
    if read_only {
        let mut permissions = fs::metadata(&path)?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions)?;
    }
    let before = access_list(&path)?;
    let created = fs::metadata(&path)?.creation_time();
    std::thread::sleep(std::time::Duration::from_millis(50));

    write_policy(&path, b"changed", ReadOnlyPolicy::Overwrite)?;

    assert_eq!(fs::read(&path)?, b"changed");
    assert_eq!(
        access_list(&path)?,
        before,
        "the folder's entries were not added"
    );
    assert!(!before.contains("(I)"), "{before}");
    assert_eq!(fs::read_to_string(&stream)?, "ZoneId=3");
    assert_eq!(fs::metadata(&path)?.creation_time(), created);
    assert_eq!(fs::metadata(&path)?.permissions().readonly(), read_only);
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    if read_only {
        let mut permissions = fs::metadata(&path)?.permissions();
        #[expect(
            clippy::permissions_set_readonly_false,
            reason = "Windows: clears the read-only attribute so the folder can be removed"
        )]
        permissions.set_readonly(false);
        fs::set_permissions(&path, permissions)?;
    }
    Ok(())
}

#[test]
fn a_save_keeps_the_files_own_access_list_streams_and_creation_time() -> Result<(), Box<dyn Error>>
{
    save_keeps_metadata(false)
}

#[test]
fn a_confirmed_read_only_overwrite_keeps_metadata_and_the_attribute() -> Result<(), Box<dyn Error>>
{
    save_keeps_metadata(true)
}
