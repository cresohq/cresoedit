//! The portable package the setup program carries: the `.zip` appended to the executable.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use zip::ZipArchive;

use crate::files::plain_relative;
use crate::{APP_EXE, APP_FOLDER, SetupError};

/// The package inside a setup program (or a plain portable `.zip`).
pub struct Payload {
    source: PathBuf,
    archive: ZipArchive<File>,
}

impl std::fmt::Debug for Payload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Payload")
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

/// A file of the package, relative to the install folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// Index in the archive.
    index: usize,
    /// Path inside the install folder (`bin/cresoedit.exe`).
    pub(crate) relative: PathBuf,
    /// The same with `/` separators, as the install record keeps it.
    pub(crate) name: String,
}

impl Payload {
    /// Opens the package in `source`: a setup program with a `.zip` appended, or the `.zip`.
    ///
    /// # Errors
    ///
    /// Returns [`SetupError::Payload`] when there is no readable package or it has no app.
    pub fn open(source: &Path) -> Result<Self, SetupError> {
        let file =
            File::open(source).map_err(|err| SetupError::io("Could not open", source, err))?;
        let archive = ZipArchive::new(file).map_err(|err| SetupError::Payload(format!("{err}")))?;
        let payload = Self {
            source: source.to_path_buf(),
            archive,
        };
        let entries = payload.entries()?;
        if !entries
            .iter()
            .any(|entry| entry.relative == Path::new(APP_EXE))
        {
            return Err(SetupError::Payload(format!(
                "{APP_FOLDER}/{APP_EXE} is missing"
            )));
        }
        Ok(payload)
    }

    /// Length of the program in front of the package: the uninstaller is that program.
    pub fn program_len(&self) -> u64 {
        self.archive.offset()
    }

    /// The package's files below `CresoEdit/`. A name that would leave the folder makes the
    /// whole package invalid.
    pub(crate) fn entries(&self) -> Result<Vec<Entry>, SetupError> {
        let mut entries = Vec::new();
        for (index, name) in self.archive.file_names().enumerate() {
            let name = name.map_err(|err| SetupError::Payload(err.to_string()))?;
            let name = name.as_ref();
            if name.ends_with('/') {
                continue;
            }
            let relative = relative_name(name)
                .ok_or_else(|| SetupError::Payload(format!("unexpected file {name}")))?;
            let name = name
                .strip_prefix(APP_FOLDER)
                .and_then(|rest| rest.strip_prefix('/'))
                .unwrap_or_default()
                .to_owned();
            entries.push(Entry {
                index,
                relative,
                name,
            });
        }
        // `file_names` and `by_index` share the central directory order; sort for a stable record.
        entries.sort_by(|a, b| a.relative.cmp(&b.relative));
        Ok(entries)
    }

    /// Writes `entry` to `dest` (its folders are created).
    pub(crate) fn extract(&mut self, entry: &Entry, dest: &Path) -> Result<(), SetupError> {
        let mut file = self
            .archive
            .by_index(entry.index)
            .map_err(|err| SetupError::Payload(format!("{}: {err}", entry.relative.display())))?;
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| SetupError::io("Could not create", parent, err))?;
        }
        let mut out =
            File::create(dest).map_err(|err| SetupError::io("Could not write", dest, err))?;
        io::copy(&mut file, &mut out).map_err(|err| {
            // A CRC mismatch shows up here as an I/O error of the reader.
            SetupError::Payload(format!("{}: {err}", entry.relative.display()))
        })?;
        Ok(())
    }

    /// Writes the program in front of the package to `dest` (the uninstaller).
    pub(crate) fn write_program(&self, dest: &Path) -> Result<(), SetupError> {
        let len = self.program_len();
        if len == 0 {
            return Err(SetupError::Payload(
                "the package has no setup program in front".into(),
            ));
        }
        let mut source = File::open(&self.source)
            .map_err(|err| SetupError::io("Could not open", &self.source, err))?;
        source
            .seek(SeekFrom::Start(0))
            .map_err(|err| SetupError::io("Could not read", &self.source, err))?;
        let mut out =
            File::create(dest).map_err(|err| SetupError::io("Could not write", dest, err))?;
        io::copy(&mut source.take(len), &mut out)
            .map_err(|err| SetupError::io("Could not write", dest, err))?;
        Ok(())
    }
}

/// `CresoEdit/bin/x.exe` as `bin/x.exe`; `None` for anything outside `CresoEdit/` or with `..`.
fn relative_name(name: &str) -> Option<PathBuf> {
    plain_relative(name.strip_prefix(APP_FOLDER)?.strip_prefix('/')?)
}

#[cfg(test)]
mod tests {
    use super::relative_name;
    use std::path::PathBuf;

    #[test]
    fn only_plain_names_inside_the_app_folder_are_accepted() {
        assert_eq!(
            relative_name("CresoEdit/bin/cresoedit.exe"),
            Some(PathBuf::from("bin/cresoedit.exe"))
        );
        for bad in [
            "Other/x",
            "CresoEdit/../x",
            "CresoEdit/a/../../x",
            "CresoEdit/C:/x",
            "CresoEdit/",
            "CresoEdit\\x",
            "CresoEdit/a\\..\\x",
            "/CresoEdit/x",
        ] {
            assert_eq!(relative_name(bad), None, "{bad}");
        }
    }
}
