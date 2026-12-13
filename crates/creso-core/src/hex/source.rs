//! The opened file that a hex buffer reads its unchanged bytes from, one page at a time.

use std::fs::{self, File, Metadata};
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use super::HexError;

/// Bytes per page read from the file.
pub const PAGE_SIZE: u64 = 64 * 1024;

/// Size, modification time, and (on Unix) identity of a file, to notice other programs'
/// changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    /// Length in bytes.
    pub len: u64,
    /// Last modification time, where the platform reports it.
    pub modified: Option<SystemTime>,
    /// Device and inode: a file replaced by rename gets a new one.
    identity: Option<(u64, u64)>,
}

impl Stamp {
    fn of(metadata: &Metadata) -> Self {
        Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            identity: identity(metadata),
        }
    }

    /// Whether the content can still be the same: same length and modification time.
    fn same_content(&self, other: &Self) -> bool {
        self.len == other.len && self.modified == other.modified
    }
}

#[cfg(unix)]
#[expect(
    clippy::unnecessary_wraps,
    reason = "other platforms have no file identity and return None"
)]
fn identity(metadata: &Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt as _;
    Some((metadata.dev(), metadata.ino()))
}

#[cfg(not(unix))]
const fn identity(_metadata: &Metadata) -> Option<(u64, u64)> {
    None
}

/// An open file. The handle stays open for the life of the source, so a file that another
/// program replaces by rename can still be read (and saved from) in its opened version.
#[derive(Debug)]
pub struct FileSource {
    id: u64,
    path: PathBuf,
    file: Mutex<File>,
    stamp: Stamp,
}

impl FileSource {
    /// Opens `path` for reading. Blocking: call off the UI thread.
    ///
    /// # Errors
    /// Fails for remote paths, paths that are not regular files, and I/O errors.
    pub fn open(path: &Path) -> Result<Arc<Self>, HexError> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        if creso_ssh::is_remote(path) {
            return Err(HexError::Remote);
        }
        let file = File::open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(HexError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path is not a regular file",
            )));
        }
        Ok(Arc::new(Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            path: path.to_path_buf(),
            file: Mutex::new(file),
            stamp: Stamp::of(&metadata),
        }))
    }

    /// Unique per opened source (page cache key).
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// The path the source was opened from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Length of the file when it was opened.
    pub const fn len(&self) -> u64 {
        self.stamp.len
    }

    /// Whether the opened file was empty.
    pub const fn is_empty(&self) -> bool {
        self.stamp.len == 0
    }

    /// The file's stamp when it was opened.
    pub const fn stamp(&self) -> Stamp {
        self.stamp
    }

    /// Whether the opened file still has the content it was opened with (another program did
    /// not rewrite it in place).
    ///
    /// # Errors
    /// Fails when the handle cannot be inspected.
    pub fn is_intact(&self) -> Result<bool, HexError> {
        let file = self.file.lock().map_err(|_| poisoned())?;
        Ok(Stamp::of(&file.metadata()?).same_content(&self.stamp))
    }

    /// Whether the file at the path is no longer the one that was opened: changed, replaced,
    /// or removed. Blocking: call off the UI thread.
    pub fn changed_on_disk(&self) -> bool {
        fs::metadata(&self.path).map_or(true, |metadata| Stamp::of(&metadata) != self.stamp)
    }

    /// Reads `buf.len()` bytes at `offset` of the opened version.
    ///
    /// # Errors
    /// Returns [`HexError::SourceChanged`] when the file was rewritten in place, or an I/O
    /// error (also for reads past the end).
    pub fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), HexError> {
        let end = offset.checked_add(buf.len() as u64);
        if end.is_none_or(|end| end > self.stamp.len) {
            return Err(HexError::Io(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "read past the end of the file",
            )));
        }
        let mut file = self.file.lock().map_err(|_| poisoned())?;
        if !Stamp::of(&file.metadata()?).same_content(&self.stamp) {
            return Err(HexError::SourceChanged);
        }
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(buf)?;
        Ok(())
    }

    /// Reads page `index` (the last page may be shorter than [`PAGE_SIZE`]).
    ///
    /// # Errors
    /// As [`Self::read_at`]; also fails for a page past the end.
    pub fn read_page(&self, index: u64) -> Result<Arc<[u8]>, HexError> {
        let start = index.saturating_mul(PAGE_SIZE);
        if start >= self.stamp.len {
            return Err(HexError::Io(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "page past the end of the file",
            )));
        }
        let len = (self.stamp.len - start).min(PAGE_SIZE);
        let mut page = vec![0; usize::try_from(len).unwrap_or(0)];
        self.read_at(start, &mut page)?;
        Ok(page.into())
    }
}

fn poisoned() -> HexError {
    HexError::Io(io::Error::other("the file handle is unusable"))
}
