use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use super::install_staged_app;

fn stage_pi_app(staging_root: &Path, version: &str) -> Result<PathBuf, Box<dyn Error>> {
    let app_dir = staging_root.join("app");
    fs::create_dir_all(app_dir.join("dist"))?;
    fs::write(
        app_dir.join("dist").join("index.js"),
        format!("#!/bin/sh\necho {version}\n"),
    )?;
    fs::write(
        app_dir.join("package.json"),
        format!(r#"{{"name":"pi-acp","version":"{version}"}}"#),
    )?;
    Ok(app_dir)
}

fn dir_entry_names(dir: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

#[cfg(unix)]
fn is_executable(path: &Path) -> Result<bool, Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;
    Ok(fs::metadata(path)?.permissions().mode() & 0o111 != 0)
}

#[test]
fn installs_and_updates_staged_pi_acp_app() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let share_parent = root.path().join("share");
    let bin_dir = root.path().join("bin");
    fs::create_dir_all(&share_parent)?;
    fs::create_dir_all(&bin_dir)?;

    let staging1 = tempfile::tempdir_in(&share_parent)?;
    let app_v1 = stage_pi_app(staging1.path(), "1.0.0")?;
    let installed = install_staged_app(&app_v1, &share_parent, &bin_dir, staging1.path())?;
    drop(staging1);

    assert_eq!(installed, bin_dir.join("pi-acp"));
    assert!(installed.is_file());
    assert!(fs::read_to_string(&installed)?.contains("1.0.0"));
    #[cfg(unix)]
    {
        assert!(is_executable(&installed)?);
        assert_eq!(
            fs::canonicalize(&installed)?,
            fs::canonicalize(share_parent.join("pi-acp/dist/index.js"))?
        );
    }

    let staging2 = tempfile::tempdir_in(&share_parent)?;
    let app_v2 = stage_pi_app(staging2.path(), "2.0.0")?;
    let updated = install_staged_app(&app_v2, &share_parent, &bin_dir, staging2.path())?;
    drop(staging2);

    assert_eq!(updated, installed);
    assert!(fs::read_to_string(&updated)?.contains("2.0.0"));
    assert!(fs::read_to_string(share_parent.join("pi-acp/package.json"))?.contains("2.0.0"));
    assert_eq!(dir_entry_names(&share_parent)?, ["pi-acp"]);
    Ok(())
}

#[test]
fn update_rolls_back_previous_pi_install_when_link_path_is_a_directory()
-> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let share_parent = root.path().join("share");
    let bin_dir = root.path().join("bin");
    fs::create_dir_all(&share_parent)?;
    fs::create_dir_all(&bin_dir)?;

    let staging1 = tempfile::tempdir_in(&share_parent)?;
    let app_v1 = stage_pi_app(staging1.path(), "1.0.0")?;
    let installed = install_staged_app(&app_v1, &share_parent, &bin_dir, staging1.path())?;
    drop(staging1);

    // Replace the final CLI link path with a directory to force link publication to fail without
    // relying on filesystem permissions.
    fs::remove_file(&installed)?;
    fs::create_dir(&installed)?;

    let staging2 = tempfile::tempdir_in(&share_parent)?;
    let app_v2 = stage_pi_app(staging2.path(), "2.0.0")?;
    let outcome = install_staged_app(&app_v2, &share_parent, &bin_dir, staging2.path());
    // Explicitly drop staging before checking the install to verify TempDir cleanup does not
    // discard the previous working adapter.
    drop(staging2);

    assert!(outcome.is_err());
    let entry = share_parent.join("pi-acp/dist/index.js");
    assert!(fs::read_to_string(&entry)?.contains("1.0.0"));
    assert!(fs::read_to_string(share_parent.join("pi-acp/package.json"))?.contains("1.0.0"));
    #[cfg(unix)]
    assert!(is_executable(&entry)?);
    assert_eq!(dir_entry_names(&share_parent)?, ["pi-acp"]);
    assert_eq!(dir_entry_names(&bin_dir)?, ["pi-acp"]);
    Ok(())
}

#[test]
fn update_preserves_previous_pi_install_when_link_staging_fails() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let share_parent = root.path().join("share");
    let bin_dir = root.path().join("bin");
    fs::create_dir_all(&share_parent)?;
    fs::create_dir_all(&bin_dir)?;

    let staging1 = tempfile::tempdir_in(&share_parent)?;
    let app_v1 = stage_pi_app(staging1.path(), "1.0.0")?;
    let installed = install_staged_app(&app_v1, &share_parent, &bin_dir, staging1.path())?;
    drop(staging1);

    // Passing a regular file as `bin_dir` fails during link preparation before the existing
    // installation directory is touched.
    let blocked_bin = root.path().join("blocked-bin");
    fs::write(&blocked_bin, "not a directory")?;

    let staging2 = tempfile::tempdir_in(&share_parent)?;
    let app_v2 = stage_pi_app(staging2.path(), "2.0.0")?;
    let outcome = install_staged_app(&app_v2, &share_parent, &blocked_bin, staging2.path());
    drop(staging2);

    assert!(outcome.is_err());
    assert!(fs::read_to_string(&installed)?.contains("1.0.0"));
    assert_eq!(dir_entry_names(&share_parent)?, ["pi-acp"]);
    Ok(())
}

#[test]
fn registry_metadata_carries_the_tarball_integrity() -> Result<(), Box<dyn Error>> {
    let packument: super::Packument = serde_json::from_str(
        r#"{
            "dist-tags": {"latest": "1.0.0"},
            "versions": {
                "1.0.0": {"dist": {
                    "tarball": "https://registry.npmjs.org/pi-acp/-/pi-acp-1.0.0.tgz",
                    "integrity": "sha512-abc"
                }},
                "0.9.0": {"dist": {"tarball": "https://registry.npmjs.org/pi-acp/-/pi-acp-0.9.0.tgz"}}
            }
        }"#,
    )?;
    let (_, latest) =
        super::pick_matching_version(&packument, "latest").ok_or("latest must resolve")?;
    assert_eq!(latest.dist.integrity.as_deref(), Some("sha512-abc"));
    let (_, old) = super::pick_matching_version(&packument, "0.9.0").ok_or("0.9.0 must resolve")?;
    assert_eq!(old.dist.integrity, None);
    Ok(())
}
