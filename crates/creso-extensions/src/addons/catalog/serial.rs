//! The highest catalog serial accepted on this machine, so an older signed catalog served
//! later (stale mirror, intercepted connection, rolled-back branch) is refused.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

use super::super::{AddonError, read_limited};

/// File in the add-on directory. Its stem is no valid add-on ID, so the inventory skips it.
const FILE: &str = "catalog-serial";
/// Sibling file locked while a catalog is checked against the serial and a newer one recorded.
/// The serial file itself is replaced on every write, so it cannot carry the lock.
const LOCK_EXTENSION: &str = "lock";
/// A decimal `u64` plus a line break fits easily.
const MAX_LEN: usize = 32;

/// Where the serial is kept inside the add-on `directory`.
pub(super) fn path(directory: &Path) -> PathBuf {
    directory.join(FILE)
}

/// Blocks until this thread holds the exclusive lock that serializes reading, comparing and
/// recording the serial at `path`, across threads and processes. Released when the returned
/// file is dropped. Run in the background.
pub(super) fn lock(path: &Path) -> Result<File, AddonError> {
    let directory = path.parent().ok_or(AddonError::Directory)?;
    fs::create_dir_all(directory)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension(LOCK_EXTENSION))?;
    file.lock()?;
    Ok(file)
}

/// The recorded serial, or 0 when none was recorded yet.
///
/// An unreadable value (for example a truncated write) also counts as 0 and is replaced by the
/// next accepted catalog, so the store never stays locked.
pub(super) fn read(path: &Path) -> Result<u64, AddonError> {
    let bytes = match File::open(path) {
        Ok(file) => match read_limited(file, MAX_LEN) {
            Ok(bytes) => bytes,
            Err(AddonError::Size) => return Ok(invalid(path)),
            Err(error) => return Err(error),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error.into()),
    };
    Ok(std::str::from_utf8(&bytes)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or_else(|| invalid(path)))
}

fn invalid(path: &Path) -> u64 {
    tracing::warn!(path = %path.display(), "ignoring an unreadable add-on catalog serial");
    0
}

/// Atomically replaces the recorded serial.
pub(super) fn record(path: &Path, serial: u64) -> Result<(), AddonError> {
    let directory = path.parent().ok_or(AddonError::Directory)?;
    fs::create_dir_all(directory)?;
    let mut file = NamedTempFile::new_in(directory)?;
    writeln!(file, "{serial}")?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}
