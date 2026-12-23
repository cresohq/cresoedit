use std::error::Error;
use std::fs;
use std::path::PathBuf;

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
        (
            PackageKind::Pacman,
            Arch::X86_64,
            "cresoedit-2.3.0-1-x86_64.pkg.tar.zst",
        ),
        (
            PackageKind::Pacman,
            Arch::Aarch64,
            "cresoedit-2.3.0-1-aarch64.pkg.tar.zst",
        ),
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
    let image = Path::new(if cfg!(windows) {
        "C:/Apps/CresoEdit.AppImage"
    } else {
        "/home/u/Apps/CresoEdit.AppImage"
    });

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
            "pacman\n",
            None,
            Some((PackageKind::Pacman, payload.clone())),
        ),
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
fn only_the_setup_programs_install_is_a_windows_setup_install() -> Result<(), Box<dyn Error>> {
    // The setup program's record names the install; the console copy in `bin` and the portable
    // folder (no record) are never updated in place.
    let dir = tempfile::tempdir()?;
    let install = dir.path().join("Programs/CresoEdit");
    fs::create_dir_all(install.join("bin"))?;
    fs::write(install.join("cresoedit.exe"), "")?;
    fs::write(install.join("bin/cresoedit.exe"), "")?;
    fs::write(
        install.join("install.json"),
        r#"{"version":"3.6.0","files":[]}"#,
    )?;
    fs::write(install.join("uninstall.exe"), "")?;
    let expected = Some(Installation {
        kind: PackageKind::WindowsSetup,
        target: install.clone(),
    });
    assert_eq!(
        Installation::detect_windows(&install, Some(&install)),
        expected
    );
    // Windows compares names without case, and the program's path may be a verbatim one.
    let shouted = PathBuf::from(install.to_string_lossy().to_uppercase() + "\\");
    assert!(Installation::detect_windows(&install, Some(&shouted)).is_some());
    if cfg!(windows) {
        let verbatim = PathBuf::from(format!(r"\\?\{}", install.display()).replace('/', r"\"));
        assert!(Installation::detect_windows(&verbatim, Some(&install)).is_some());
    }
    #[cfg(windows)]
    {
        // `%LOCALAPPDATA%` reached through a junction (or an 8.3 short name) is the same folder.
        let linked = dir.path().join("Linked");
        let made = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&linked)
            .arg(dir.path().join("Programs"))
            .output()?;
        assert!(made.status.success(), "{made:?}");
        let standard = linked.join("CresoEdit");
        assert!(Installation::detect_windows(&install, Some(&standard)).is_some());
        assert!(Installation::detect_windows(&standard, Some(&install)).is_some());
    }
    // A copy of the install elsewhere: setup would update the standard folder, not this one.
    let copy = dir.path().join("Copy/CresoEdit");
    fs::create_dir_all(&copy)?;
    fs::write(copy.join("install.json"), "{}")?;
    assert_eq!(Installation::detect_windows(&copy, Some(&install)), None);
    assert_eq!(Installation::detect_windows(&install, None), None);
    // Outside the standard folder (here a temporary one) a real lookup finds nothing.
    assert_eq!(
        Installation::detect(&install.join("cresoedit.exe"), None),
        None
    );
    assert_eq!(
        Installation::detect(&install.join("bin/cresoedit.exe"), None),
        None
    );

    let portable = dir.path().join("Portable/CresoEdit");
    fs::create_dir_all(&portable)?;
    fs::write(portable.join("cresoedit.exe"), "")?;
    assert_eq!(
        Installation::detect(&portable.join("cresoedit.exe"), None),
        None
    );
    Ok(())
}

#[test]
fn only_the_windows_setup_needs_a_signature_and_exists_for_x86_64_only() {
    let version = semver::Version::new(2, 3, 0);
    assert_eq!(
        PackageKind::WindowsSetup.asset_name(&version, Arch::X86_64),
        Some(String::from("cresoedit-2.3.0-windows-x86_64-setup.exe"))
    );
    assert_eq!(
        PackageKind::WindowsSetup.asset_name(&version, Arch::Aarch64),
        None
    );
    for kind in [
        PackageKind::AppImage,
        PackageKind::Tarball,
        PackageKind::Deb,
        PackageKind::Pacman,
        PackageKind::System,
    ] {
        assert!(!kind.is_signed());
    }
    assert!(PackageKind::WindowsSetup.is_signed());
}
