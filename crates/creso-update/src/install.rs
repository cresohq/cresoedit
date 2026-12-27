//! How this CresoEdit was installed, which decides what an update replaces.

use std::path::{Path, PathBuf};

use semver::Version;

/// File next to the binary that names the package it came from. Written by
/// `scripts/package-linux.sh` (and `system` by distribution packages such as the AUR's
/// `cresoedit-bin`); a build without it (`cargo build`) is not checked for updates automatically.
pub(crate) const MARKER_FILE: &str = "package-kind";

/// The install record `cresoedit-setup.exe` writes into the install folder. A Windows build with
/// it was installed by the setup program; the portable ZIP has none.
pub(crate) const SETUP_RECORD: &str = "install.json";

/// A Linux package format of the releases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageKind {
    /// A single `.AppImage` file.
    AppImage,
    /// The `.tar.gz` archive, extracted anywhere.
    Tarball,
    /// The `.deb` package, installed by the system's package manager.
    Deb,
    /// The pacman package of the releases (`.pkg.tar.zst`), installed with `pacman -U`.
    Pacman,
    /// A distribution package (for example the AUR's `cresoedit-bin`). Its package manager
    /// updates it; CresoEdit only tells about new releases.
    System,
    /// Windows: installed by the signed per-user setup program, which also installs updates.
    WindowsSetup,
}

impl PackageKind {
    /// The kind a marker file names.
    fn from_marker(text: &str) -> Option<Self> {
        match text.trim() {
            "appimage" => Some(Self::AppImage),
            "tar.gz" => Some(Self::Tarball),
            "deb" => Some(Self::Deb),
            "pacman" => Some(Self::Pacman),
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
            Self::Pacman => Some(format!("cresoedit-{version}-1-{}.pkg.tar.zst", arch.name())),
            Self::System => None,
            Self::WindowsSetup => matches!(arch, Arch::X86_64)
                .then(|| format!("cresoedit-{version}-windows-{}-setup.exe", arch.name())),
        }
    }

    /// Whether a package of this kind must carry a signature by the pinned release key.
    #[must_use]
    pub const fn is_signed(self) -> bool {
        matches!(self, Self::WindowsSetup)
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
        let Ok(marker) = std::fs::read_to_string(payload.join(MARKER_FILE)) else {
            return if cfg!(windows) {
                let local = crate::rehearsal::current().sandbox.map_or_else(
                    || std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
                    |sandbox| Some(sandbox.join("LocalAppData")),
                );
                let standard = local.map(|local| local.join(r"Programs\CresoEdit"));
                Self::detect_windows(payload, standard.as_deref())
            } else {
                None
            };
        };
        let kind = PackageKind::from_marker(&marker)?;
        let target = match kind {
            // Without the variable the image was unpacked by hand: nothing to replace.
            PackageKind::AppImage => appimage.filter(|path| path.is_absolute())?.to_path_buf(),
            PackageKind::Tarball
            | PackageKind::Deb
            | PackageKind::Pacman
            | PackageKind::System
            | PackageKind::WindowsSetup => payload.to_path_buf(),
        };
        Some(Self { kind, target })
    }

    /// A Windows install by the setup program: its record lies next to the program, in the folder
    /// the setup program installs to (`standard`). A copy of that folder elsewhere is not one:
    /// the setup program would update the standard folder instead. The record's content belongs
    /// to the setup program; only its presence counts here.
    pub(crate) fn detect_windows(payload: &Path, standard: Option<&Path>) -> Option<Self> {
        let in_place = standard.is_some_and(|standard| same_folder(payload, standard));
        (in_place && payload.join(SETUP_RECORD).is_file()).then(|| Self {
            kind: PackageKind::WindowsSetup,
            target: payload.to_path_buf(),
        })
    }
}

/// Whether two Windows paths name the same folder: compared without regard to case or a
/// trailing separator, as Windows compares names. Spellings that differ beyond that (an 8.3 short
/// name, `%LOCALAPPDATA%` behind a junction) are resolved by the file system.
fn same_folder(a: &Path, b: &Path) -> bool {
    same_spelling(a, b)
        || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if same_spelling(&a, &b))
}

/// [`same_folder`] by the text of the paths alone.
fn same_spelling(a: &Path, b: &Path) -> bool {
    let key = |path: &Path| {
        let text = path.to_string_lossy().replace('/', "\\");
        text.strip_prefix(r"\\?\")
            .unwrap_or(&text)
            .trim_end_matches('\\')
            .to_lowercase()
    };
    key(a) == key(b)
}

#[cfg(test)]
mod tests;
