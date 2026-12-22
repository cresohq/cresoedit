//! The install record: which version is installed, which files setup put there, and which
//! integrations it created. Upgrade and uninstall touch nothing this record does not name.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::SetupError;

/// File name of the record inside the install folder.
pub const MANIFEST_NAME: &str = "install.json";

/// What setup installed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Installed version.
    pub version: String,
    /// Files setup wrote, relative to the install folder with `/` separators.
    pub files: Vec<String>,
    /// The Explorer menu entries were created.
    #[serde(default)]
    pub explorer: bool,
    /// The `bin` folder was added to the user's `PATH`.
    #[serde(default)]
    pub path: bool,
}

impl Manifest {
    /// Reads the record of the install in `dir`; `Ok(None)` when there is none.
    ///
    /// # Errors
    ///
    /// Returns [`SetupError::Io`] when the record exists but cannot be read or parsed.
    pub fn read(dir: &Path) -> Result<Option<Self>, SetupError> {
        let path = dir.join(MANIFEST_NAME);
        match fs::read(&path) {
            // Notepad and Windows PowerShell write UTF-8 with a byte order mark.
            Ok(bytes) => {
                serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes))
                    .map(Some)
                    .map_err(|err| SetupError::io("Could not read", &path, err.into()))
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(SetupError::io("Could not read", &path, err)),
        }
    }

    /// Writes the record into `dir`.
    ///
    /// # Errors
    ///
    /// Returns [`SetupError::Io`] when it cannot be written.
    pub fn write(&self, dir: &Path) -> Result<(), SetupError> {
        let path = dir.join(MANIFEST_NAME);
        let text = serde_json::to_vec_pretty(self)
            .map_err(|err| SetupError::io("Could not write", &path, err.into()))?;
        fs::write(&path, text).map_err(|err| SetupError::io("Could not write", &path, err))
    }
}

#[cfg(test)]
mod tests {
    use super::{MANIFEST_NAME, Manifest};

    #[test]
    fn a_record_with_a_byte_order_mark_is_read() -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let record = Manifest {
            version: "3.6.0".into(),
            files: vec!["cresoedit.exe".into()],
            explorer: true,
            path: false,
        };
        let text = serde_json::to_vec(&record)?;
        std::fs::write(
            temp.path().join(MANIFEST_NAME),
            [b"\xEF\xBB\xBF".as_slice(), &text].concat(),
        )?;
        assert_eq!(Manifest::read(temp.path())?, Some(record));
        assert_eq!(Manifest::read(&temp.path().join("missing"))?, None);
        Ok(())
    }
}
