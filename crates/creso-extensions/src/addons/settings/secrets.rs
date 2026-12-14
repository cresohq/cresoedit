//! Secret setting values in the private credential folder: one file per extension and setting
//! (`extension-credentials/<id>/<setting>`), never in the config.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use super::super::{valid_id, valid_segment};

/// Reads and writes secret setting values. Every method touches the disk: call off the UI thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretStore {
    root: PathBuf,
}

impl SecretStore {
    /// The credential folder in CresoEdit's configuration directory, or `None` when the platform
    /// has none.
    pub fn for_user() -> Option<Self> {
        dirs::config_dir().map(|config| Self::new(&config.join("cresoedit")))
    }

    /// The credential folder inside `config`.
    pub fn new(config: &Path) -> Self {
        Self {
            root: config.join("extension-credentials"),
        }
    }

    fn folder(&self, extension: &str) -> io::Result<PathBuf> {
        if valid_id(extension) {
            Ok(self.root.join(extension))
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid extension id",
            ))
        }
    }

    fn file(&self, extension: &str, setting: &str) -> io::Result<PathBuf> {
        if valid_segment(setting) {
            Ok(self.folder(extension)?.join(setting))
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid setting id",
            ))
        }
    }

    /// The stored secret, or `None` when the user set none.
    ///
    /// # Errors
    /// Fails for invalid ids and unreadable files.
    pub fn read(&self, extension: &str, setting: &str) -> io::Result<Option<String>> {
        match fs::read_to_string(self.file(extension, setting)?) {
            Ok(value) => Ok(Some(value)),
            Err(error) if is_missing(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Stores `value`, replacing an earlier one atomically. The file is readable by the user only.
    ///
    /// # Errors
    /// Fails for invalid ids or values and when the file cannot be written.
    pub fn store(&self, extension: &str, setting: &str, value: &str) -> io::Result<()> {
        if !super::valid_secret(value) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid secret",
            ));
        }
        let target = self.file(extension, setting)?;
        let folder = self.folder(extension)?;
        create_private_dir(&folder)?;
        // `NamedTempFile` creates the file with mode 0600 on Unix.
        let mut file = tempfile::NamedTempFile::new_in(&folder)?;
        file.write_all(value.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(target).map_err(|error| error.error)?;
        Ok(())
    }

    /// Deletes the stored secret. Succeeds when none was stored.
    ///
    /// # Errors
    /// Fails for invalid ids and when the file cannot be deleted.
    pub fn clear(&self, extension: &str, setting: &str) -> io::Result<()> {
        match fs::remove_file(self.file(extension, setting)?) {
            Err(error) if !is_missing(&error) => Err(error),
            _ => Ok(()),
        }
    }

    /// Ids of the settings of `extension` that have a stored secret.
    ///
    /// # Errors
    /// Fails for an invalid id and an unreadable folder.
    pub fn stored(&self, extension: &str) -> io::Result<BTreeSet<String>> {
        let entries = match fs::read_dir(self.folder(extension)?) {
            Ok(entries) => entries,
            // A file here is the credential of a package with `credential_help`.
            Err(error) if is_missing(&error) || error.kind() == io::ErrorKind::NotADirectory => {
                return Ok(BTreeSet::new());
            }
            Err(error) => return Err(error),
        };
        let mut ids = BTreeSet::new();
        for entry in entries {
            let entry = entry?;
            if let Some(name) = entry.file_name().to_str()
                && valid_segment(name)
                && entry.file_type()?.is_file()
            {
                ids.insert(name.to_owned());
            }
        }
        Ok(ids)
    }

    /// Deletes every secret setting of `extension`, after it was removed. Leaves the credential
    /// file of a package with `credential_help` alone.
    ///
    /// # Errors
    /// Fails for an invalid id and when the folder cannot be deleted.
    pub fn remove_extension(&self, extension: &str) -> io::Result<()> {
        let folder = self.folder(extension)?;
        match fs::symlink_metadata(&folder) {
            Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(folder),
            Ok(_) => Ok(()),
            Err(error) if is_missing(&error) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

fn is_missing(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
}

fn create_private_dir(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
