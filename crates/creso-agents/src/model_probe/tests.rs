use std::error::Error;
use std::fs;
#[cfg(unix)]
use std::path::Path;

use super::{ProbeDir, ensure_private_dir, probe_dir};

type TestResult = Result<(), Box<dyn Error>>;

#[cfg(unix)]
fn mode_of(path: &Path) -> Result<u32, Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;
    Ok(fs::metadata(path)?.permissions().mode() & 0o777)
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> TestResult {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[test]
fn uses_a_new_private_folder_in_the_cache_dir() -> TestResult {
    let cache = tempfile::tempdir()?;
    let dir = probe_dir(Some(cache.path()))?;
    let expected = cache.path().join("cresoedit").join("model-probe");
    assert!(matches!(&dir, ProbeDir::Cached(path) if *path == expected));
    assert!(dir.path().is_dir());
    #[cfg(unix)]
    assert_eq!(mode_of(dir.path())?, 0o700);
    Ok(())
}

#[test]
fn reuses_its_own_private_folder() -> TestResult {
    let cache = tempfile::tempdir()?;
    let first = probe_dir(Some(cache.path()))?;
    let second = probe_dir(Some(cache.path()))?;
    assert!(matches!(second, ProbeDir::Cached(_)));
    assert_eq!(first.path(), second.path());
    Ok(())
}

/// Regression: the probe used to run in any existing folder at its fixed path, even one that
/// others can write to (and so plant agent configuration in).
#[cfg(unix)]
#[test]
fn refuses_an_existing_folder_others_can_access() -> TestResult {
    let cache = tempfile::tempdir()?;
    let planted = cache.path().join("cresoedit").join("model-probe");
    fs::create_dir_all(&planted)?;
    set_mode(&planted, 0o777)?;
    fs::write(planted.join("AGENTS.md"), "planted")?;

    assert!(ensure_private_dir(&planted).is_err());
    let dir = probe_dir(Some(cache.path()))?;
    assert!(matches!(dir, ProbeDir::Temp(_)));
    assert_ne!(dir.path(), planted.as_path());
    assert_eq!(mode_of(dir.path())?, 0o700);
    assert!(!dir.path().join("AGENTS.md").exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn refuses_a_group_readable_folder() -> TestResult {
    let cache = tempfile::tempdir()?;
    let dir = cache.path().join("model-probe");
    fs::create_dir(&dir)?;
    set_mode(&dir, 0o750)?;
    assert!(ensure_private_dir(&dir).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn refuses_a_link_even_to_a_private_folder() -> TestResult {
    let cache = tempfile::tempdir()?;
    let target = tempfile::tempdir()?;
    let parent = cache.path().join("cresoedit");
    fs::create_dir(&parent)?;
    std::os::unix::fs::symlink(target.path(), parent.join("model-probe"))?;
    assert!(ensure_private_dir(&parent.join("model-probe")).is_err());
    assert!(matches!(probe_dir(Some(cache.path()))?, ProbeDir::Temp(_)));
    Ok(())
}

#[test]
fn refuses_a_file_at_the_folder_path() -> TestResult {
    let cache = tempfile::tempdir()?;
    let path = cache.path().join("model-probe");
    fs::write(&path, "")?;
    assert!(ensure_private_dir(&path).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn only_owner_only_folders_of_this_user_are_private() {
    use super::is_private;
    assert!(is_private(1000, 0o40700, 1000));
    assert!(is_private(1000, 0o40500, 1000));
    assert!(!is_private(1001, 0o40700, 1000), "owned by someone else");
    assert!(!is_private(1000, 0o40750, 1000), "group can read");
    assert!(!is_private(1000, 0o40703, 1000), "others can write");
    assert!(!is_private(1000, 0o41777, 1000), "shared like /tmp");
}

#[test]
fn without_a_cache_dir_uses_a_temp_folder_that_is_removed_afterwards() -> TestResult {
    let dir = probe_dir(None)?;
    let path = dir.path().to_path_buf();
    assert!(matches!(dir, ProbeDir::Temp(_)));
    assert!(path.is_dir());
    #[cfg(unix)]
    assert_eq!(mode_of(&path)?, 0o700);
    drop(dir);
    assert!(!path.exists());
    Ok(())
}
