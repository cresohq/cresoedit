//! `(length, mtime)` identity of a file as the editor last read or wrote it.
//!
//! A save compares it with the file right before writing, so a change made by another program
//! since the tab was loaded is refused instead of silently overwritten.

use std::fs;
use std::path::Path;
use std::time::SystemTime;

use crate::{CoreError, Document};

/// Size and modification time of a local file at one point in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskStamp {
    len: u64,
    modified: SystemTime,
}

impl DiskStamp {
    /// Builds a stamp from a file's length and modification time.
    pub const fn new(len: u64, modified: SystemTime) -> Self {
        Self { len, modified }
    }

    /// Reads the stamp of a local file (blocking `stat`).
    ///
    /// `None` for remote paths, missing files, and file systems without modification times.
    pub fn read(path: &Path) -> Option<Self> {
        if creso_ssh::is_remote(path) {
            return None;
        }
        let meta = fs::metadata(path).ok()?;
        Some(Self::new(meta.len(), meta.modified().ok()?))
    }
}

impl From<DiskStamp> for (u64, SystemTime) {
    fn from(stamp: DiskStamp) -> Self {
        (stamp.len, stamp.modified)
    }
}

impl Document {
    /// The file's stamp when this text was last read from or written to its path, if known.
    pub const fn disk_stamp(&self) -> Option<DiskStamp> {
        self.disk_stamp
    }

    /// Records the stamp of the file a completed save just wrote (`None` when unknown).
    pub const fn set_disk_stamp(&mut self, stamp: Option<DiskStamp>) {
        self.disk_stamp = stamp;
    }

    /// Reads the stamp of `path` right after its text was read (blocking `stat`).
    pub(super) fn record_disk_stamp(&mut self) {
        self.disk_stamp = self.path.as_deref().and_then(DiskStamp::read);
    }
}

/// Fails with [`CoreError::ChangedOnDisk`] when `path` no longer has the `expected` stamp.
///
/// Blocking (`stat`). An unknown stamp never blocks: no stamp recorded, a remote path, or a file
/// that is gone (saving recreates it).
///
/// # Errors
///
/// Returns [`CoreError::ChangedOnDisk`] when both stamps are known and differ.
pub fn ensure_unchanged_on_disk(path: &Path, expected: Option<DiskStamp>) -> Result<(), CoreError> {
    let Some(expected) = expected else {
        return Ok(());
    };
    match DiskStamp::read(path) {
        Some(current) if current != expected => Err(CoreError::ChangedOnDisk {
            path: path.to_path_buf(),
        }),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{Duration, SystemTime};

    use super::{DiskStamp, ensure_unchanged_on_disk};
    use crate::{CoreError, Document, DocumentId};

    #[test]
    fn unchanged_file_and_unknown_stamps_pass() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a.txt");
        fs::write(&path, "one")?;
        let stamp = DiskStamp::read(&path);
        assert!(stamp.is_some());
        ensure_unchanged_on_disk(&path, stamp)?;
        ensure_unchanged_on_disk(&path, None)?;
        // A deleted file is recreated by the save, not refused.
        fs::remove_file(&path)?;
        ensure_unchanged_on_disk(&path, stamp)?;
        assert_eq!(DiskStamp::read(&path), None);
        Ok(())
    }

    #[test]
    fn changed_length_or_mtime_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a.txt");
        fs::write(&path, "one")?;
        let stamp = DiskStamp::read(&path).ok_or("no stamp")?;

        fs::write(&path, "one\nappended by another program\n")?;
        let result = ensure_unchanged_on_disk(&path, Some(stamp));
        assert!(matches!(result, Err(CoreError::ChangedOnDisk { .. })));

        // Same length, older modification time.
        fs::write(&path, "two")?;
        let old = SystemTime::now() - Duration::from_secs(3600);
        let result = ensure_unchanged_on_disk(&path, Some(DiskStamp::new(3, old)));
        assert!(matches!(result, Err(CoreError::ChangedOnDisk { .. })));
        Ok(())
    }

    #[test]
    fn loading_records_the_stamp_and_rename_forgets_it() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a.txt");
        fs::write(&path, "one")?;
        let mut doc = Document::from_file(DocumentId::new(1), path.clone())?;
        assert_eq!(doc.disk_stamp(), DiskStamp::read(&path));
        assert!(doc.disk_stamp().is_some());
        doc.rebind_path(dir.path().join("b.txt"));
        assert_eq!(doc.disk_stamp(), None);
        Ok(())
    }

    #[test]
    fn remote_paths_have_no_stamp() {
        assert_eq!(
            DiskStamp::read(std::path::Path::new("ssh://host/tmp/a.txt")),
            None
        );
    }
}
