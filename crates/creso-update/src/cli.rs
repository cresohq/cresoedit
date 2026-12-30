//! Updates of the `cresocli` command, a single program from a `cresocli-…` archive of a release.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use semver::Version;
use zip::ZipArchive;

use crate::UpdateError;
use crate::apply::{not_writable, reset_dir, sibling};
use crate::checksum::CHECKSUM_SUFFIX;
use crate::release::{Package, Release};
use crate::signature::{SIGNATURE_SUFFIX, release_key};
use crate::verify::fetch_verified;

mod managed;
mod replace;

pub use managed::{CliReport, FoundCli, ManagedCli, PathHint, PathLine};
pub use replace::clean_replaced as clean_replaced_cli;

/// The program inside the archive (`scripts/package-cli.sh`).
const PROGRAM_IN_ARCHIVE: &str = "cresocli/cresocli";
/// The same in the archive for Windows.
const PROGRAM_IN_ZIP: &str = "cresocli/cresocli.exe";
/// How the name of the archive for Windows ends.
const ZIP: &str = ".zip";

/// How the running `cresocli` was installed, which decides who updates it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliInstall {
    /// Unpacked from a release archive: `cresocli update` replaces this file.
    Standalone(PathBuf),
    /// Installed by Homebrew.
    Homebrew,
    /// Built by `cargo install`.
    Cargo,
    /// Installed by the system's package manager.
    System,
    /// Run from the build folder of a checkout.
    Development,
}

impl CliInstall {
    /// Finds out how the program at `exe` was installed. Links are followed, so an update
    /// replaces the program and not a link to it. `cargo_home` is the folder of Cargo.
    #[must_use]
    pub fn detect(exe: &Path, cargo_home: Option<&Path>) -> Self {
        let program = exe.canonicalize().unwrap_or_else(|_| exe.to_path_buf());
        let has_component = |name: &str| program.iter().any(|part| part == OsStr::new(name));
        let folder = program.parent().unwrap_or_else(|| Path::new(""));
        if has_component("Cellar") {
            return Self::Homebrew;
        }
        // Cargo keeps this folder next to everything it builds.
        if folder.join(".fingerprint").is_dir() {
            return Self::Development;
        }
        let cargo_bin = cargo_home
            .map(|home| home.join("bin"))
            .map(|bin| bin.canonicalize().unwrap_or(bin));
        if cargo_bin.is_some_and(|bin| bin == folder) {
            return Self::Cargo;
        }
        let in_usr = program.starts_with("/usr") && !program.starts_with("/usr/local");
        if in_usr || program.starts_with("/bin") || program.starts_with("/nix/store") {
            return Self::System;
        }
        Self::Standalone(program)
    }
}

/// The archive of `cresocli` in `release` for this computer. It counts only together with its
/// checksum file.
#[must_use]
pub fn cli_package(release: &Release) -> Option<Package> {
    package_for(release, platform()?, release_key().is_some())
}

/// The platform in the archive's name; `None` where no `cresocli` is released.
const fn platform() -> Option<&'static str> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("linux-x86_64")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some("linux-aarch64")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("macos-arm64")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("windows-x86_64")
    } else {
        None
    }
}

/// The archive for Windows also needs its signature, and this program a pinned key for it, as
/// the setup program does.
fn package_for(release: &Release, platform: &str, key_pinned: bool) -> Option<Package> {
    let is_signed = platform.starts_with("windows-");
    if is_signed && !key_pinned {
        return None;
    }
    let suffix = if is_signed { ZIP } else { ".tar.gz" };
    let name = format!("cresocli-{}-{platform}{suffix}", release.version);
    let signature_url = if is_signed {
        let signature = release.asset(&format!("{name}{SIGNATURE_SUFFIX}"))?;
        Some(signature.url.clone())
    } else {
        None
    };
    Some(Package {
        asset: release.asset(&name)?.clone(),
        checksum_url: release
            .asset(&format!("{name}{CHECKSUM_SUFFIX}"))?
            .url
            .clone(),
        signature_url,
    })
}

/// Downloads `package` and replaces `program` with the `cresocli` in it.
///
/// The old program stays in place until the new one matched its checksum, started, and reported
/// `version`; the swap itself is a single rename. A running `cresocli` keeps its old file. On
/// Windows, where a running program cannot be replaced, that file is moved aside first
/// ([`clean_replaced_cli`]).
///
/// # Errors
/// When the folder cannot be written, the download fails or does not match, or the new program
/// does not run on this computer.
pub fn apply_cli_update(
    package: &Package,
    version: &Version,
    program: &Path,
) -> Result<(), UpdateError> {
    replace_program(package, version, program, fetch_verified)
}

/// [`apply_cli_update`] with a given download.
fn replace_program(
    package: &Package,
    version: &Version,
    program: &Path,
    fetch: impl FnOnce(&Package, &Path) -> Result<(), UpdateError>,
) -> Result<(), UpdateError> {
    put_program(package, version, program, fetch, |new| {
        replace::replace(new, program)
    })
}

/// Downloads `package` next to `program` and lets `place` put the `cresocli` in it there, once
/// it matched its checksum, started, and reported `version`. Leaves nothing else behind.
fn put_program(
    package: &Package,
    version: &Version,
    program: &Path,
    fetch: impl FnOnce(&Package, &Path) -> Result<(), UpdateError>,
    place: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<(), UpdateError> {
    let is_zip = package.asset.name.ends_with(ZIP);
    if is_zip && package.signature_url.is_none() {
        return Err(UpdateError::Signature(String::from(
            "the release has no signature for it",
        )));
    }
    let staging = sibling(program, ".update")?;
    // Before the download: a folder that cannot be written fails at once.
    reset_dir(&staging).map_err(|err| not_writable(err.into(), program.parent()))?;
    let archive = staging.join("archive");
    let unpack = if is_zip { unpack_zip } else { unpack_tar };
    let result = fetch(package, &archive)
        .and_then(|()| unpack(&archive, &staging))
        .and_then(|new| {
            check_version(&new, version)?;
            place(&new).map_err(|err| not_writable(err.into(), program.parent()))
        });
    let _ = fs::remove_dir_all(&staging);
    result
}

/// [`unpack_tar`] for the archive for Windows.
fn unpack_zip(archive: &Path, staging: &Path) -> Result<PathBuf, UpdateError> {
    let damaged = |err: zip::result::ZipError| UpdateError::Archive(err.to_string());
    let mut archive = ZipArchive::new(fs::File::open(archive)?).map_err(damaged)?;
    let mut source = archive.by_name(PROGRAM_IN_ZIP).map_err(damaged)?;
    let program = staging.join("cresocli.exe");
    let mut target = fs::File::create_new(&program)?;
    io::copy(&mut source, &mut target)?;
    target.sync_all()?;
    drop(target);
    make_executable(&program)?;
    Ok(program)
}

/// Unpacks only the program and returns its path.
fn unpack_tar(archive: &Path, staging: &Path) -> Result<PathBuf, UpdateError> {
    let mut command = Command::new("tar");
    creso_core::child_env::sanitize(&mut command);
    let output = command
        .arg("-xzf")
        .arg(archive)
        .arg("--no-same-owner")
        .arg("-C")
        .arg(staging)
        .arg(PROGRAM_IN_ARCHIVE)
        .stdin(Stdio::null())
        .output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = stderr.lines().next().unwrap_or("tar failed").trim();
        return Err(UpdateError::Archive(reason.to_owned()));
    }
    let program = staging.join(PROGRAM_IN_ARCHIVE);
    if !fs::symlink_metadata(&program)?.is_file() {
        return Err(UpdateError::Archive(String::from("cresocli is missing")));
    }
    make_executable(&program)?;
    Ok(program)
}

#[cfg(unix)]
fn make_executable(program: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(program, fs::Permissions::from_mode(0o755))
}

/// Windows knows a program by its name.
#[cfg(not(unix))]
#[expect(clippy::unnecessary_wraps, reason = "other systems can fail here")]
const fn make_executable(_: &Path) -> io::Result<()> {
    Ok(())
}

/// Starts the new program once: one that does not run here must not replace one that does.
fn check_version(program: &Path, version: &Version) -> Result<(), UpdateError> {
    let mut command = Command::new(program);
    creso_core::child_env::hide_console(&mut command);
    let output = command.arg("--version").stdin(Stdio::null()).output()?;
    let reported = String::from_utf8_lossy(&output.stdout);
    if output.status.success() && reported.trim() == format!("cresocli {version}") {
        Ok(())
    } else {
        Err(UpdateError::Archive(format!(
            "it does not run as cresocli {version} on this computer"
        )))
    }
}

#[cfg(test)]
mod tests;
