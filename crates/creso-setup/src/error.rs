//! Why a setup step stopped.

use std::io;
use std::path::PathBuf;

/// Why setup could not install, upgrade, or uninstall CresoEdit.
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    /// A file operation failed.
    #[error("{action} {path}: {source}")]
    Io {
        /// What setup was doing (`"Could not write"`).
        action: &'static str,
        /// The file or folder.
        path: PathBuf,
        /// The system's reason.
        source: io::Error,
    },
    /// The package appended to the setup program is missing or damaged.
    #[error("The setup package is damaged: {0}. Download it again.")]
    Payload(String),
    /// The install folder exists but holds no install record of CresoEdit Setup.
    #[error(
        "{0} exists but was not installed by CresoEdit Setup. Remove or rename it yourself, \
         then run setup again."
    )]
    Foreign(PathBuf),
    /// The installed version is newer than the one this setup carries.
    #[error(
        "CresoEdit {installed} is installed and this setup has the older {offered}. Run setup with \
         --allow-downgrade to install it anyway."
    )]
    Downgrade {
        /// Version in the install record.
        installed: String,
        /// Version of this setup.
        offered: String,
    },
    /// CresoEdit runs, or another program holds one of its files.
    #[error("CresoEdit is running or {0} is open in another program. Close it and try again.")]
    InUse(PathBuf),
    /// Another setup holds the lock next to the install folder.
    #[error(
        "Another CresoEdit setup is running ({0}). If none is, delete that file and try again."
    )]
    Busy(PathBuf),
    /// Reading or writing the registry failed.
    #[error("Could not change the registry: {0}")]
    Registry(String),
    /// Creating or removing the Start menu shortcut failed.
    #[error("Could not create the Start menu shortcut: {0}")]
    Shortcut(String),
    /// A step after the new files were in place failed and the previous state was restored.
    #[error("Setup stopped and restored the previous installation: {0}")]
    RolledBack(Box<Self>),
    /// A step failed and putting the previous state back did not fully work either.
    #[error(
        "Setup stopped ({cause}) and could not restore everything: {detail}. Nothing else was \
         deleted; move the folders back by hand if CresoEdit does not start."
    )]
    RollbackIncomplete {
        /// Why setup stopped.
        cause: Box<Self>,
        /// What could not be restored, with the folders involved.
        detail: String,
    },
    /// The install folder is a link or junction; setup does not work through it.
    #[error("{0} is a link or junction. Setup only works on a real folder.")]
    Linked(PathBuf),
    /// There is no install record to uninstall from.
    #[error("CresoEdit Setup has not installed CresoEdit in {0}.")]
    NotInstalled(PathBuf),
    /// An update did not happen; the text says why and which version stays.
    #[error("The update failed: {0}")]
    UpdateFailed(String),
}

impl SetupError {
    /// An I/O error with the step and path it belongs to.
    pub(crate) fn io(action: &'static str, path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io {
            action,
            path: path.into(),
            source,
        }
    }
}
