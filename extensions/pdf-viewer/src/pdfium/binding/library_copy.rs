//! A copy of the embedded PDFium library on disk, for systems that can only load a library from
//! a file (Windows).
//!
//! The copy is named after a hash of its contents, written atomically, and checked byte for byte
//! before every load. While a [`LibraryCopy`] lives, its file is open without write or delete
//! sharing on Windows, so nobody can swap it between the check and the load.

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

/// A verified copy of the library, locked against writes while this value lives.
#[derive(Debug)]
pub(crate) struct LibraryCopy {
    path: PathBuf,
    _guard: File,
}

impl LibraryCopy {
    /// Writes `bytes` to `dir` unless an identical copy is already there, and locks it.
    ///
    /// # Errors
    /// Fails when the copy cannot be written, or a different file holds its name and cannot
    /// be replaced.
    pub(crate) fn open(dir: &Path, bytes: &[u8]) -> io::Result<Self> {
        let path = dir.join(format!("creso-pdfium-{:016x}.dll", fnv1a(bytes)));
        if let Some(copy) = Self::verified(&path, bytes)? {
            return Ok(copy);
        }
        let mut staged = tempfile::Builder::new()
            .prefix("creso-pdfium-")
            .suffix(".tmp")
            .tempfile_in(dir)?;
        staged.write_all(bytes)?;
        staged.as_file().sync_all()?;
        if let Err(error) = staged.persist(&path) {
            // Another process may have written the same copy and still hold it open.
            return Self::verified(&path, bytes)?.ok_or(error.error);
        }
        Self::verified(&path, bytes)?
            .ok_or_else(|| io::Error::other("the PDFium copy changed while it was written"))
    }

    /// The copy's path, for the loader.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// The copy at `path` if it holds exactly `bytes`, locked; `None` when it is missing or
    /// differs.
    fn verified(path: &Path, bytes: &[u8]) -> io::Result<Option<Self>> {
        let mut file = match open_locked(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if file.metadata()?.len() != bytes.len() as u64 {
            return Ok(None);
        }
        let mut contents = Vec::with_capacity(bytes.len());
        file.read_to_end(&mut contents)?;
        Ok((contents == bytes).then(|| Self {
            path: path.to_owned(),
            _guard: file,
        }))
    }
}

/// Opens `path` for reading, shared only with other readers on Windows.
fn open_locked(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        /// `FILE_SHARE_READ`: others may read and map the file, but not write or delete it.
        const FILE_SHARE_READ: u32 = 0x0000_0001;
        options.share_mode(FILE_SHARE_READ);
    }
    options.open(path)
}

/// FNV-1a 64-bit hash, only to give different libraries different names.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests;
