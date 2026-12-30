//! In-app updates for the Linux packages of CresoEdit and the Windows setup program: looks up the
//! latest GitHub release, downloads the package that matches the installation, verifies its
//! checksum (and on Windows its signature against a pinned key) and puts it in place. No UI;
//! every function that touches the network or the disk blocks and belongs on a background
//! thread.
//!
//! It also updates the `cresocli` command ([`apply_cli_update`]) and installs
//! and removes it for the app ([`ManagedCli`]).
//!
//! macOS updates of the app go through Sparkle and do not use this crate. Windows updates must be
//! signed with [`WINDOWS_RELEASE_KEY`], those of `cresocli` as well.

mod apply;
mod checksum;
mod cli;
mod download;
mod install;
mod menu_entry;
mod rehearsal;
mod release;
mod schedule;
mod setup;
mod signature;
mod verify;

use std::path::PathBuf;

pub use apply::{Installed, apply_update};
pub use cli::{
    CliInstall, CliReport, FoundCli, ManagedCli, PathHint, PathLine, apply_cli_update,
    clean_replaced_cli, cli_package,
};
pub use install::{Arch, Installation, PackageKind};
pub use menu_entry::repair_menu_entry;
pub use release::{
    Asset, AvailableUpdate, Package, Release, available_update, fetch_latest_release,
};
pub use schedule::{CHECK_INTERVAL_SECONDS, read_last_check, seconds_until_due, write_last_check};
pub use semver::Version;
pub use setup::{SETUP_RESULT_FILE, SetupResult, clean_staged, start_setup, take_setup_result};
pub use signature::{
    SIGNATURE_SUFFIX, WINDOWS_RELEASE_KEY, trusted_comment, verify_file, windows_updates_enabled,
};

/// Why an update could not be found or installed.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    /// The request failed or the server answered with an error.
    #[error("Could not reach the update server: {0}")]
    Http(#[from] Box<ureq::Error>),
    /// GitHub answers no more requests from this network for now.
    #[error(
        "GitHub allows only a limited number of requests per hour from one network, and that limit is used up. Try again in an hour."
    )]
    RateLimited,
    /// Reading or writing a file failed.
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// The release list could not be read.
    #[error("The release information is not valid: {0}")]
    Release(String),
    /// The downloaded package is not the one the release lists.
    #[error("The download does not match its checksum. Nothing was installed.")]
    ChecksumMismatch,
    /// The download is not signed with the pinned release key for this file.
    #[error("The download is not signed by CresoEdit ({0}). Nothing was installed.")]
    Signature(String),
    /// The download is larger or smaller than the release says.
    #[error("The download is incomplete. Nothing was installed.")]
    SizeMismatch,
    /// The release has no package for this installation.
    #[error(
        "This release has no package for this installation. Download it from the release page."
    )]
    NoPackage,
    /// The folder of the installation cannot be written.
    #[error("CresoEdit cannot write to {0}. Update it the way it was installed.")]
    NotWritable(PathBuf),
    /// A `cresocli` is there already, and it stays as it is.
    #[error("{0} is there already. Nothing was changed.")]
    CliExists(PathBuf),
    /// The user's shell does not say in which folders another `cresocli` could be.
    #[error("The shell did not name its PATH, so another cresocli may be installed.")]
    PathUnknown,
    /// The downloaded archive does not contain CresoEdit.
    #[error("The downloaded archive is not a CresoEdit package: {0}")]
    Archive(String),
}
