//! In-app updates for the Linux packages of CresoEdit: looks up the latest GitHub release,
//! downloads the package that matches the installation, verifies its checksum and puts it in
//! place. No UI; every function that touches the network or the disk blocks and belongs on a
//! background thread.
//!
//! macOS updates go through Sparkle and do not use this crate.

mod apply;
mod checksum;
mod download;
mod install;
mod release;
mod schedule;
mod verify;

use std::path::PathBuf;

pub use apply::{Installed, apply_update};
pub use install::{Arch, Installation, PackageKind};
pub use release::{
    Asset, AvailableUpdate, Package, Release, available_update, fetch_latest_release,
};
pub use schedule::{CHECK_INTERVAL_SECONDS, read_last_check, seconds_until_due, write_last_check};
pub use semver::Version;

/// Why an update could not be found or installed.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    /// The request failed or the server answered with an error.
    #[error("Could not reach the update server: {0}")]
    Http(#[from] Box<ureq::Error>),
    /// Reading or writing a file failed.
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// The release list could not be read.
    #[error("The release information is not valid: {0}")]
    Release(String),
    /// The downloaded package is not the one the release lists.
    #[error("The download does not match its checksum. Nothing was installed.")]
    ChecksumMismatch,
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
    /// The downloaded archive does not contain CresoEdit.
    #[error("The downloaded archive is not a CresoEdit package: {0}")]
    Archive(String),
}
