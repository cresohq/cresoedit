use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use super::install_staged_app;
use crate::test_fixtures::{InstallDirs, dir_entry_names};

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

/// Installs `version` into `dirs.share` with its link in `bin_dir`. The outer error is a failed test
/// setup. Its staging folder is gone afterwards, so checks also see what removing it breaks.
fn install(
    dirs: &InstallDirs,
    version: &str,
    bin_dir: &Path,
) -> Result<Result<PathBuf, String>, Box<dyn Error>> {
    let staging = tempfile::tempdir_in(&dirs.share)?;
    let app = stage_pi_app(staging.path(), version)?;
    Ok(install_staged_app(
        &app,
        &dirs.share,
        bin_dir,
        staging.path(),
    ))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> Result<bool, Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;
    Ok(fs::metadata(path)?.permissions().mode() & 0o111 != 0)
}

#[test]
fn installs_and_updates_staged_pi_acp_app() -> Result<(), Box<dyn Error>> {
    let dirs = InstallDirs::new()?;

    let installed = install(&dirs, "1.0.0", &dirs.bin)??;

    assert_eq!(installed, dirs.bin.join("pi-acp"));
    assert!(installed.is_file());
    assert!(fs::read_to_string(&installed)?.contains("1.0.0"));
    #[cfg(unix)]
    {
        assert!(is_executable(&installed)?);
        assert_eq!(
            fs::canonicalize(&installed)?,
            fs::canonicalize(dirs.share.join("pi-acp/dist/index.js"))?
        );
    }

    let updated = install(&dirs, "2.0.0", &dirs.bin)??;

    assert_eq!(updated, installed);
    assert!(fs::read_to_string(&updated)?.contains("2.0.0"));
    assert!(fs::read_to_string(dirs.share.join("pi-acp/package.json"))?.contains("2.0.0"));
    assert_eq!(dir_entry_names(&dirs.share)?, ["pi-acp"]);
    Ok(())
}

#[test]
fn update_rolls_back_previous_pi_install_when_link_path_is_a_directory()
-> Result<(), Box<dyn Error>> {
    let dirs = InstallDirs::new()?;

    let installed = install(&dirs, "1.0.0", &dirs.bin)??;

    // Replace the final CLI link path with a directory to force link publication to fail without
    // relying on filesystem permissions.
    fs::remove_file(&installed)?;
    fs::create_dir(&installed)?;

    let outcome = install(&dirs, "2.0.0", &dirs.bin)?;

    assert!(outcome.is_err());
    let entry = dirs.share.join("pi-acp/dist/index.js");
    assert!(fs::read_to_string(&entry)?.contains("1.0.0"));
    assert!(fs::read_to_string(dirs.share.join("pi-acp/package.json"))?.contains("1.0.0"));
    #[cfg(unix)]
    assert!(is_executable(&entry)?);
    assert_eq!(dir_entry_names(&dirs.share)?, ["pi-acp"]);
    assert_eq!(dir_entry_names(&dirs.bin)?, ["pi-acp"]);
    Ok(())
}

#[test]
fn update_preserves_previous_pi_install_when_link_staging_fails() -> Result<(), Box<dyn Error>> {
    let dirs = InstallDirs::new()?;

    let installed = install(&dirs, "1.0.0", &dirs.bin)??;

    // Passing a regular file as `bin_dir` fails during link preparation before the existing
    // installation directory is touched.
    let blocked_bin = dirs.root().join("blocked-bin");
    fs::write(&blocked_bin, "not a directory")?;

    let outcome = install(&dirs, "2.0.0", &blocked_bin)?;

    assert!(outcome.is_err());
    assert!(fs::read_to_string(&installed)?.contains("1.0.0"));
    assert_eq!(dir_entry_names(&dirs.share)?, ["pi-acp"]);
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
