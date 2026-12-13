//! Writing a hex buffer: streamed into a temporary file next to the target, then put in place
//! by the same crash-safe save as text files. Untouched bytes are copied unchanged.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use super::source::FileSource;
use super::{HexError, HexSnapshot};
use crate::document::{ReadOnlyPolicy, atomic_write_with_policy};

/// Where a save goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HexSaveTarget {
    /// Replace the opened file. Without `overwrite`, fails with [`HexError::Conflict`] when
    /// another program changed it since it was opened.
    InPlace {
        /// The user confirmed replacing a file that changed on disk.
        overwrite: bool,
    },
    /// Write to a new path (the save dialog confirmed replacing an existing file there).
    SaveAs(PathBuf),
}

/// A finished save.
#[derive(Debug, Clone)]
pub struct HexSaved {
    /// The path that was written.
    pub path: PathBuf,
    /// The written file, opened for reading; the buffer continues with it.
    pub source: Arc<FileSource>,
    /// Size and modification time of the written file (to ignore the file watcher's echo).
    pub stamp: Option<(u64, SystemTime)>,
}

/// Writes `snapshot` for the buffer opened from `origin`. Blocking: call off the UI thread.
///
/// # Errors
/// Returns [`HexError::Conflict`] for a changed original, [`HexError::SourceChanged`] when an
/// original was rewritten in place, [`HexError::Save`] when the target cannot be written (read
/// only, locked), or an I/O error. Nothing is changed on disk when it fails.
pub fn save(
    snapshot: &HexSnapshot,
    origin: &FileSource,
    target: &HexSaveTarget,
) -> Result<HexSaved, HexError> {
    let path = match target {
        HexSaveTarget::InPlace { overwrite } => {
            if !overwrite && origin.changed_on_disk() {
                return Err(HexError::Conflict);
            }
            origin.path().to_path_buf()
        }
        HexSaveTarget::SaveAs(path) => path.clone(),
    };
    if creso_ssh::is_remote(&path) {
        return Err(HexError::Remote);
    }
    write(snapshot, &path)?;
    let source = FileSource::open(&path)?;
    let stamp = source.stamp();
    Ok(HexSaved {
        stamp: stamp.modified.map(|modified| (stamp.len, modified)),
        path,
        source,
    })
}

fn write(snapshot: &HexSnapshot, path: &Path) -> Result<(), HexError> {
    let mut failure = None;
    let result = atomic_write_with_policy(path, ReadOnlyPolicy::Refuse, |writer| {
        snapshot.write_to(writer).map_err(|error| {
            let io = std::io::Error::other(error.to_string());
            failure = Some(error);
            io
        })
    });
    match (result, failure) {
        (Ok(()), _) => Ok(()),
        (Err(_), Some(error)) => Err(error),
        (Err(crate::CoreError::Io(error)), None) => Err(HexError::Io(error)),
        (Err(error), None) => Err(HexError::Save(error)),
    }
}
