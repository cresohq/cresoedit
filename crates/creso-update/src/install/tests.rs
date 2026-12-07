use std::error::Error;
use std::fs;

use super::*;

#[test]
fn package_names_match_the_release_script() -> Result<(), Box<dyn Error>> {
    let version = Version::parse("2.3.0")?;
    for (kind, arch, name) in [
        (
            PackageKind::AppImage,
            Arch::X86_64,
            "CresoEdit-2.3.0-x86_64.AppImage",
        ),
        (
            PackageKind::AppImage,
            Arch::Aarch64,
            "CresoEdit-2.3.0-aarch64.AppImage",
        ),
        (
            PackageKind::Tarball,
            Arch::X86_64,
            "cresoedit-2.3.0-linux-x86_64.tar.gz",
        ),
        (
            PackageKind::Tarball,
            Arch::Aarch64,
            "cresoedit-2.3.0-linux-aarch64.tar.gz",
        ),
        (PackageKind::Deb, Arch::X86_64, "cresoedit_2.3.0_amd64.deb"),
        (PackageKind::Deb, Arch::Aarch64, "cresoedit_2.3.0_arm64.deb"),
    ] {
        assert_eq!(kind.asset_name(&version, arch).as_deref(), Some(name));
    }
    // A distribution package comes from its package manager, not from the release.
    for arch in [Arch::X86_64, Arch::Aarch64] {
        assert_eq!(PackageKind::System.asset_name(&version, arch), None);
    }
    Ok(())
}

#[test]
fn the_marker_next_to_the_binary_names_the_package() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let payload = dir.path().join("lib/cresoedit");
    fs::create_dir_all(&payload)?;
    let exe = payload.join("cresoedit");
    let image = Path::new("/home/u/Apps/CresoEdit.AppImage");

    // A plain build has no marker.
    assert_eq!(Installation::detect(&exe, Some(image)), None);

    for (marker, appimage, expected) in [
        (
            "tar.gz\n",
            None,
            Some((PackageKind::Tarball, payload.clone())),
        ),
        ("deb", None, Some((PackageKind::Deb, payload.clone()))),
        (
            "system\n",
            Some(image),
            Some((PackageKind::System, payload.clone())),
        ),
        (
            "appimage",
            Some(image),
            Some((PackageKind::AppImage, image.to_path_buf())),
        ),
        ("appimage", None, None),
        ("appimage", Some(Path::new("relative.AppImage")), None),
        ("flatpak", None, None),
    ] {
        fs::write(payload.join(MARKER_FILE), marker)?;
        let expected = expected.map(|(kind, target)| Installation { kind, target });
        assert_eq!(Installation::detect(&exe, appimage), expected, "{marker}");
    }
    Ok(())
}

#[test]
fn only_replaced_installations_restart_by_themselves() {
    let at = |kind, target: &str| Installation {
        kind,
        target: PathBuf::from(target),
    };
    assert_eq!(
        at(PackageKind::AppImage, "/a/CresoEdit.AppImage").restart_path(),
        Some(PathBuf::from("/a/CresoEdit.AppImage"))
    );
    assert_eq!(
        at(PackageKind::Tarball, "/opt/cresoedit/lib/cresoedit").restart_path(),
        Some(PathBuf::from("/opt/cresoedit/lib/cresoedit/cresoedit"))
    );
    assert_eq!(
        at(PackageKind::Deb, "/usr/lib/cresoedit").restart_path(),
        None
    );
    assert_eq!(
        at(PackageKind::System, "/opt/cresoedit/lib/cresoedit").restart_path(),
        None
    );
}
