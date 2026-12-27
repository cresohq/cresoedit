//! Per-user Windows setup for CresoEdit: installs the portable package into
//! `%LOCALAPPDATA%\Programs\CresoEdit`, upgrades it in place with a rollback, and uninstalls it.
//!
//! The setup program is this crate's binary with the portable `.zip` appended ([`Payload`]).
//! Everything it creates outside the install folder (the Start menu shortcut, the uninstall entry,
//! and the opt-in Explorer menu and `PATH` entry) is recorded in the folder's [`Manifest`], and
//! upgrade and uninstall only remove what that record names and still points at this install.
//! Folders an interrupted run left next to the install folder go with the next run (`leftovers`).
//! User data (`%APPDATA%\cresoedit`) is never touched.
//!
//! [`Locations::sandbox`] moves every location, including the registry ([`FileRegistry`]), into
//! one folder, so install, upgrade, and uninstall can be tried without changing the user profile.

mod error;
mod files;
mod install;
mod integration;
mod leftovers;
mod locations;
mod manifest;
mod path_env;
mod payload;
mod registry;
mod shell;
#[cfg(test)]
mod test_support;
mod uninstall;
mod update;

pub use error::SetupError;
pub use install::{InstallOptions, Installed, install};
pub use integration::{Integrations, UNINSTALL_KEY};
pub use locations::Locations;
pub use manifest::{MANIFEST_NAME, Manifest};
pub use path_env::{add_entry, remove_entry};
pub use payload::Payload;
#[cfg(windows)]
pub use registry::UserRegistry;
pub use registry::{FileRegistry, Registry, Value};
pub use shell::{Shell, SystemShell};
pub use uninstall::{Uninstalled, uninstall};
pub use update::{UpdateOutcome, failure, finish_update, update, write_outcome};

/// Name of the folder inside the payload and of the install folder.
pub const APP_FOLDER: &str = "CresoEdit";
/// The app the Start menu, the Explorer menu, and the uninstall entry start.
pub const APP_EXE: &str = "cresoedit.exe";
/// The console program for terminals; its folder is what the opt-in `PATH` entry adds.
pub const CLI_DIR: &str = "bin";
/// The uninstaller the setup leaves in the install folder (the setup program without payload).
pub const UNINSTALLER: &str = "uninstall.exe";
/// Version of this setup program and of the app it carries.
pub const SETUP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Windows PowerShell by its full path: a `powershell.exe` next to the setup program (in a
/// Downloads folder, say) must never run instead.
#[cfg(windows)]
pub(crate) fn powershell() -> std::path::PathBuf {
    std::env::var_os("SystemRoot")
        .map_or_else(
            || std::path::PathBuf::from(r"C:\Windows"),
            std::path::PathBuf::from,
        )
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}
