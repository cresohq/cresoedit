use std::error::Error;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use super::*;
use crate::release::Package;

type TestResult = Result<(), Box<dyn Error>>;

fn write(path: &Path, text: &str) -> TestResult {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text)?;
    Ok(())
}

/// Packs `tree/cresoedit` like the release archive and returns the staging folder holding it.
fn pack(dir: &Path, tree: &Path) -> Result<(PathBuf, PathBuf), Box<dyn Error>> {
    let staging = dir.join("staging");
    fs::create_dir_all(&staging)?;
    let archive = staging.join("cresoedit-2.3.0-linux-x86_64.tar.gz");
    let status = Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(tree)
        .arg("cresoedit")
        .status()?;
    assert!(status.success());
    Ok((staging, archive))
}

/// An installed 2.2.0 in `prefix`, next to files of other programs.
fn install_old(prefix: &Path) -> TestResult {
    write(&prefix.join("lib/cresoedit/cresoedit"), "old program")?;
    write(&prefix.join("lib/cresoedit/package-kind"), "tar.gz")?;
    write(&prefix.join("lib/cresoedit/removed-in-new-version"), "x")?;
    write(&prefix.join("lib/other-program/data"), "keep me")?;
    write(
        &prefix.join("share/applications/cresoedit.desktop"),
        "old entry",
    )?;
    write(&prefix.join("share/applications/other.desktop"), "keep me")?;
    Ok(())
}

#[test]
fn the_archive_replaces_the_program_folder_and_nothing_else() -> TestResult {
    let dir = tempfile::tempdir()?;
    let prefix = dir.path().join("prefix");
    install_old(&prefix)?;

    let tree = dir.path().join("tree");
    write(
        &tree.join("cresoedit/lib/cresoedit/cresoedit"),
        "new program",
    )?;
    write(&tree.join("cresoedit/lib/cresoedit/package-kind"), "tar.gz")?;
    write(
        &tree.join("cresoedit/share/applications/cresoedit.desktop"),
        "new entry",
    )?;
    write(
        &tree.join("cresoedit/share/icons/hicolor/scalable/apps/cresoedit.svg"),
        "<svg/>",
    )?;
    let (staging, archive) = pack(dir.path(), &tree)?;

    let payload = prefix.join("lib/cresoedit");
    replace_payload(&archive, &staging, &payload)?;

    assert_eq!(
        fs::read_to_string(payload.join("cresoedit"))?,
        "new program"
    );
    assert!(!payload.join("removed-in-new-version").exists());
    assert!(!prefix.join("lib/.cresoedit.previous").exists());
    assert_eq!(
        fs::read_to_string(prefix.join("lib/other-program/data"))?,
        "keep me"
    );
    assert_eq!(
        fs::read_to_string(prefix.join("share/applications/cresoedit.desktop"))?,
        "new entry"
    );
    assert_eq!(
        fs::read_to_string(prefix.join("share/applications/other.desktop"))?,
        "keep me"
    );
    assert!(
        prefix
            .join("share/icons/hicolor/scalable/apps/cresoedit.svg")
            .is_file()
    );
    Ok(())
}

#[test]
fn the_rest_of_an_interrupted_update_does_not_block_the_next_one() -> TestResult {
    let dir = tempfile::tempdir()?;
    let prefix = dir.path().join("prefix");
    install_old(&prefix)?;
    write(&prefix.join("lib/.cresoedit.previous/cresoedit"), "older")?;

    let tree = dir.path().join("tree");
    write(&tree.join("cresoedit/lib/cresoedit/cresoedit"), "new")?;
    let (staging, archive) = pack(dir.path(), &tree)?;

    let payload = prefix.join("lib/cresoedit");
    replace_payload(&archive, &staging, &payload)?;

    assert_eq!(fs::read_to_string(payload.join("cresoedit"))?, "new");
    assert!(!prefix.join("lib/.cresoedit.previous").exists());
    Ok(())
}

#[test]
fn an_archive_without_the_program_leaves_the_installation_alone() -> TestResult {
    let dir = tempfile::tempdir()?;
    let prefix = dir.path().join("prefix");
    install_old(&prefix)?;

    let tree = dir.path().join("tree");
    write(&tree.join("cresoedit/README"), "not a package")?;
    let (staging, archive) = pack(dir.path(), &tree)?;

    let payload = prefix.join("lib/cresoedit");
    let result = replace_payload(&archive, &staging, &payload);
    assert!(matches!(result, Err(UpdateError::Archive(_))));
    assert_eq!(
        fs::read_to_string(payload.join("cresoedit"))?,
        "old program"
    );

    // The same for a file that is no archive at all.
    fs::write(&archive, "garbage")?;
    let result = replace_payload(&archive, &staging, &payload);
    assert!(matches!(result, Err(UpdateError::Archive(_))));
    assert_eq!(
        fs::read_to_string(payload.join("cresoedit"))?,
        "old program"
    );
    Ok(())
}

#[test]
#[cfg(unix)]
fn the_appimage_is_replaced_in_place_and_stays_executable() -> TestResult {
    let dir = tempfile::tempdir()?;
    let image = dir.path().join("CresoEdit.AppImage");
    fs::write(&image, "old image")?;
    let partial = sibling(&image, ".update")?;
    assert_eq!(partial, dir.path().join(".CresoEdit.AppImage.update"));
    fs::write(&partial, "new image")?;

    install_appimage(&partial, &image)?;

    assert_eq!(fs::read_to_string(&image)?, "new image");
    assert!(!partial.exists());
    assert_eq!(fs::metadata(&image)?.permissions().mode() & 0o777, 0o755);
    Ok(())
}

#[test]
fn a_read_only_installation_is_named_in_the_error() {
    let denied = || UpdateError::Io(io::Error::from(io::ErrorKind::PermissionDenied));
    let dir = Path::new("/opt/cresoedit/lib");
    assert!(matches!(
        not_writable(denied(), Some(dir)),
        UpdateError::NotWritable(path) if path == dir
    ));
    // Other errors keep their own message.
    assert!(matches!(
        not_writable(UpdateError::ChecksumMismatch, Some(dir)),
        UpdateError::ChecksumMismatch
    ));
    assert!(matches!(not_writable(denied(), None), UpdateError::Io(_)));
}

#[test]
fn a_release_without_a_package_cannot_be_installed() -> TestResult {
    let update = AvailableUpdate {
        version: semver::Version::new(2, 3, 0),
        page_url: String::from("https://github.com/cresohq/cresoedit/releases/tag/v2.3.0"),
        package: None,
    };
    let installation = Installation {
        kind: PackageKind::Deb,
        target: PathBuf::from("/usr/lib/cresoedit"),
    };
    let dir = tempfile::tempdir()?;
    let result = apply_update(&update, &installation, dir.path());
    assert!(matches!(result, Err(UpdateError::NoPackage)));
    Ok(())
}

#[test]
fn a_distribution_package_is_never_replaced() -> TestResult {
    let dir = tempfile::tempdir()?;
    let payload = dir.path().join("lib/cresoedit");
    fs::create_dir_all(&payload)?;
    write(&payload.join("cresoedit"), "old")?;
    let update = AvailableUpdate {
        version: semver::Version::new(2, 3, 0),
        page_url: String::from("https://github.com/cresohq/cresoedit/releases/tag/v2.3.0"),
        // Even a package would not be used: the address is never fetched.
        package: Some(Package {
            asset: crate::release::Asset {
                name: String::from("cresoedit-2.3.0-linux-x86_64.tar.gz"),
                url: String::from("https://invalid.example/package"),
                size: 1,
            },
            checksum_url: String::from("https://invalid.example/package.sha256"),
            signature_url: None,
        }),
    };
    let installation = Installation {
        kind: PackageKind::System,
        target: payload.clone(),
    };
    #[cfg(windows)]
    for kind in [PackageKind::AppImage, PackageKind::Deb] {
        let linux = Installation {
            kind,
            target: payload.clone(),
        };
        assert!(matches!(
            apply_update(&update, &linux, dir.path()),
            Err(UpdateError::NoPackage)
        ));
    }
    let result = apply_update(&update, &installation, &dir.path().join("downloads"));
    assert!(matches!(result, Err(UpdateError::NoPackage)));
    assert_eq!(fs::read_to_string(payload.join("cresoedit"))?, "old");
    assert!(!dir.path().join("downloads").exists());
    Ok(())
}

#[test]
fn a_windows_setup_update_needs_windows_and_a_signature() -> TestResult {
    let dir = tempfile::tempdir()?;
    let name = "cresoedit-2.3.0-windows-x86_64-setup.exe";
    let update = AvailableUpdate {
        version: semver::Version::new(2, 3, 0),
        page_url: String::from("https://github.com/cresohq/cresoedit/releases/tag/v2.3.0"),
        // Never fetched: without a signature nothing goes to the network.
        package: Some(Package {
            asset: crate::release::Asset {
                name: name.to_owned(),
                url: String::from("https://invalid.example/setup.exe"),
                size: 1,
            },
            checksum_url: String::from("https://invalid.example/setup.exe.sha256"),
            signature_url: None,
        }),
    };
    let installation = Installation {
        kind: PackageKind::WindowsSetup,
        target: dir.path().join("CresoEdit"),
    };
    let downloads = dir.path().join("updates");
    let result = apply_update(&update, &installation, &downloads);
    if cfg!(windows) {
        assert!(
            matches!(result, Err(UpdateError::Signature(_))),
            "{result:?}"
        );
    } else {
        assert!(matches!(result, Err(UpdateError::NoPackage)), "{result:?}");
    }
    assert!(!downloads.join(name).exists());
    assert!(!downloads.join(format!("{name}.part")).exists());
    Ok(())
}
