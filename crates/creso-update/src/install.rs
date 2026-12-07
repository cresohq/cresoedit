//! How this CresoEdit was installed, which decides what an update replaces.

use std::path::{Path, PathBuf};

use semver::Version;

/// File next to the binary that names the package it came from. Written by
/// `scripts/package-linux.sh` (and `system` by distribution packages such as the AUR's
/// `cresoedit-bin`); a build without it (`cargo build`) is not checked for updates automatically.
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
    /// A distribution package (for example the AUR's `cresoedit-bin`). Its package manager
    /// updates it; CresoEdit only tells about new releases.
    System,
}

impl PackageKind {
    /// The kind a marker file names.
    fn from_marker(text: &str) -> Option<Self> {
        match text.trim() {
            "appimage" => Some(Self::AppImage),
            "tar.gz" => Some(Self::Tarball),
            "deb" => Some(Self::Deb),
            "system" => Some(Self::System),
            _ => None,
        }
    }

    /// File name of this package in a release. `scripts/package-linux.sh` writes the same names.
    /// `None` for [`Self::System`]: releases carry no package that CresoEdit could install.
    #[must_use]
    pub fn asset_name(self, version: &Version, arch: Arch) -> Option<String> {
        match self {
            Self::AppImage => Some(format!("CresoEdit-{version}-{}.AppImage", arch.name())),
            Self::Tarball => Some(format!("cresoedit-{version}-linux-{}.tar.gz", arch.name())),
            Self::Deb => Some(format!("cresoedit_{version}_{}.deb", arch.debian_name())),
            Self::System => None,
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
    /// (`lib/cresoedit`) for the other kinds. A [`PackageKind::System`] install is never
    /// replaced; its target is only informational.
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
            PackageKind::Tarball | PackageKind::Deb | PackageKind::System => payload.to_path_buf(),
        };
        Some(Self { kind, target })
    }

    /// What to start after an update was put in place. `None` when the system installs it.
    #[must_use]
    pub fn restart_path(&self) -> Option<PathBuf> {
        match self.kind {
            PackageKind::AppImage => Some(self.target.clone()),
            PackageKind::Tarball => Some(self.target.join("cresoedit")),
            PackageKind::Deb | PackageKind::System => None,
        }
    }
}

#[cfg(test)]
mod tests;
