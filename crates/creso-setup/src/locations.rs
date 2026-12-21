//! Where setup puts things.

use std::env;
use std::path::{Path, PathBuf};

use crate::APP_FOLDER;

/// The folders setup writes to, and whether the registry is the user's or a sandbox file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locations {
    /// The install folder (`%LOCALAPPDATA%\Programs\CresoEdit`).
    pub install_dir: PathBuf,
    /// The Start menu folder the shortcut goes in.
    pub start_menu_dir: PathBuf,
    /// The registry file of a sandbox; `None` uses the user's registry.
    pub registry_file: Option<PathBuf>,
}

impl Locations {
    /// The current user's folders, from `%LOCALAPPDATA%` and `%APPDATA%`.
    pub fn for_user() -> Option<Self> {
        let local = env::var_os("LOCALAPPDATA").map(PathBuf::from)?;
        let roaming = env::var_os("APPDATA").map(PathBuf::from)?;
        Some(Self {
            install_dir: local.join("Programs").join(APP_FOLDER),
            start_menu_dir: roaming.join(r"Microsoft\Windows\Start Menu\Programs"),
            registry_file: None,
        })
    }

    /// Everything inside `root`: the install folder, the Start menu folder, and `registry.json`
    /// in place of the user's registry. Nothing outside `root` changes.
    pub fn sandbox(root: &Path) -> Self {
        Self {
            install_dir: root.join(r"LocalAppData\Programs").join(APP_FOLDER),
            start_menu_dir: root.join("StartMenu"),
            registry_file: Some(root.join("registry.json")),
        }
    }

    /// The folder the install folder lives in (the lock and the staging folders go there).
    pub fn parent(&self) -> PathBuf {
        self.install_dir
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    }

    /// The Start menu shortcut.
    pub fn shortcut(&self) -> PathBuf {
        self.start_menu_dir.join(format!("{APP_FOLDER}.lnk"))
    }
}
