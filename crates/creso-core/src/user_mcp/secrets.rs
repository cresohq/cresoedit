//! Secret environment values of user MCP servers in the private credential folder: one file per
//! server and variable (`mcp-credentials/<key>/<NAME>`), never in the config.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::private_file;

use super::{valid_env_name, valid_env_value, valid_key};

/// Reads and writes secret values of user MCP servers. Every method touches the disk: call off
/// the UI thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserMcpSecrets {
    root: PathBuf,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

impl UserMcpSecrets {
    /// The credential folder in CresoEdit's configuration directory, or `None` when the platform
    /// has none.
    pub fn for_user() -> Option<Self> {
        crate::paths::config_base().map(|config| Self::new(&config.join("cresoedit")))
    }

    /// The credential folder inside `config`.
    pub fn new(config: &Path) -> Self {
        Self {
            root: config.join("mcp-credentials"),
        }
    }

    fn folder(&self, key: &str) -> io::Result<PathBuf> {
        if valid_key(key) {
            Ok(self.root.join(key))
        } else {
            Err(invalid("invalid MCP server name"))
        }
    }

    fn file(&self, key: &str, name: &str) -> io::Result<PathBuf> {
        if valid_env_name(name) {
            Ok(self.folder(key)?.join(name))
        } else {
            Err(invalid("invalid variable name"))
        }
    }

    /// The stored secret, or `None` when none is stored.
    ///
    /// # Errors
    /// Fails for invalid names and unreadable files.
    pub fn read(&self, key: &str, name: &str) -> io::Result<Option<String>> {
        private_file::read(&self.file(key, name)?)
    }

    /// Stores `value`, replacing an earlier one atomically. The file is readable by the user only.
    ///
    /// # Errors
    /// Fails for invalid names or values and when the file cannot be written.
    pub fn store(&self, key: &str, name: &str, value: &str) -> io::Result<()> {
        if value.is_empty() || !valid_env_value(value) {
            return Err(invalid("invalid secret"));
        }
        self.file(key, name)?;
        private_file::write(&self.folder(key)?, name, value.as_bytes())
    }

    /// Deletes the stored secret. Succeeds when none was stored.
    ///
    /// # Errors
    /// Fails for invalid names and when the file cannot be deleted.
    pub fn clear(&self, key: &str, name: &str) -> io::Result<()> {
        private_file::remove(&self.file(key, name)?)
    }

    /// Deletes every secret of server `key`, after it was removed. Succeeds when none exist.
    ///
    /// # Errors
    /// Fails for an invalid name and when the folder cannot be deleted.
    pub fn remove_server(&self, key: &str) -> io::Result<()> {
        let folder = self.folder(key)?;
        match fs::symlink_metadata(&folder) {
            Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(folder),
            Ok(_) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }
}
