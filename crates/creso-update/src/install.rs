//! How this CresoEdit was installed, which decides what an update replaces.

use std::path::{Path, PathBuf};

use semver::Version;

/// File next to the binary that names the package it came from. Written by
/// `scripts/package-linux.sh`; a build without it (`cargo build`, a distribution's own package)
/// is not updated in place.
pub(crate) const MARKER_FILE: &str = "package-kind";

/// A Linux package format of the releases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageKind {
    /// A single `.AppImage` file.
    AppImage,
    /// The `.tar.gz` archive, extracted anywhere.
    Tarball,
    /// The `.deb` package, installed by the system's package manager.
    Deb,
}

impl PackageKind {
    /// The kind a marker file names.
    fn from_marker(text: &str) -> Option<Self> {
        match text.trim() {
            "appimage" => Some(Self::AppImage),
            "tar.gz" => Some(Self::Tarball),
            "deb" => Some(Self::Deb),
            _ => None,
        }
    }

    /// File name of this package in a release. `scripts/package-linux.sh` writes the same names.
    #[must_use]
    pub fn asset_name(self, version: &Version, arch: Arch) -> String {
        match self {
            Self::AppImage => format!("CresoEdit-{version}-{}.AppImage", arch.name()),
            Self::Tarball => format!("cresoedit-{version}-linux-{}.tar.gz", arch.name()),
            Self::Deb => format!("cresoedit_{version}_{}.deb", arch.debian_name()),
        }
    }
}

/// A processor architecture the releases are built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    /// 64-bit x86.
    X86_64,
    /// 64-bit ARM.
    Aarch64,
}

impl Arch {
    /// The architecture this binary was built for, if releases exist for it.
    #[must_use]
    pub const fn current() -> Option<Self> {
        if cfg!(target_arch = "x86_64") {
            Some(Self::X86_64)
        } else if cfg!(target_arch = "aarch64") {
            Some(Self::Aarch64)
        } else {
            None
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64",
            Self::Aarch64 => "aarch64",
        }
    }

    const fn debian_name(self) -> &'static str {
        match self {
            Self::X86_64 => "amd64",
            Self::Aarch64 => "arm64",
        }
    }
}

/// A packaged installation of CresoEdit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    /// The package it came from.
    pub kind: PackageKind,
    /// What an update replaces: the `.AppImage` file, or the folder that holds the binary
    /// (`lib/cresoedit`) for the other kinds.
    pub target: PathBuf,
}

impl Installation {
    /// Finds out how the running binary was installed.
    ///
    /// `exe` is the path of the binary and `appimage` the `APPIMAGE` variable, which the
    /// `AppImage` runtime sets to the file it runs. `None` for a build that no package installed.
    #[must_use]
    pub fn detect(exe: &Path, appimage: Option<&Path>) -> Option<Self> {
        let payload = exe.parent()?;
        let marker = std::fs::read_to_string(payload.join(MARKER_FILE)).ok()?;
        let kind = PackageKind::from_marker(&marker)?;
        let target = match kind {
            // Without the variable the image was unpacked by hand: nothing to replace.
            PackageKind::AppImage => appimage.filter(|path| path.is_absolute())?.to_path_buf(),
            PackageKind::Tarball | PackageKind::Deb => payload.to_path_buf(),
        };
        Some(Self { kind, target })
    }

    /// What to start after an update was put in place. `None` when the system installs it.
    #[must_use]
    pub fn restart_path(&self) -> Option<PathBuf> {
        match self.kind {
            PackageKind::AppImage => Some(self.target.clone()),
            PackageKind::Tarball => Some(self.target.join("cresoedit")),
            PackageKind::Deb => None,
        }
    }
}

#[cfg(test)]
mod tests {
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
            assert_eq!(kind.asset_name(&version, arch), name);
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
    }
}
