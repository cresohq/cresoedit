//! Changing the limits of a running store, clearing stored history, and measuring its size.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use super::{HistoryLimits, HistoryStore, LOG_FILE, State, apply_record};
use crate::compact;
use crate::error::HistoryError;
use crate::in_use::{self, InUse};
use crate::log;

/// Objects this young may belong to a change being recorded right now (stored before its version
/// is logged), so a compaction of a running store leaves them for the next one.
const IN_FLIGHT_GRACE: Duration = Duration::from_mins(1);

impl HistoryStore {
    /// Uses `limits` from now on. A loaded store compacts right away when they changed; a store
    /// that is not loaded yet compacts on its first use, because the last compaction remembers
    /// the limits it ran with. Returns whether the limits changed.
    ///
    /// # Errors
    ///
    /// Returns an error when the compacted log cannot be written.
    pub fn apply_limits(&self, limits: HistoryLimits) -> Result<bool, HistoryError> {
        {
            let mut current = self.limits.lock().unwrap_or_else(PoisonError::into_inner);
            if *current == limits {
                return Ok(false);
            }
            *current = limits;
        }
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.loaded {
            self.compact_loaded(&mut state, limits)?;
        }
        Ok(true)
    }

    /// Compacts the log of a loaded store, keeping the content this session still compares
    /// against so later versions never point at deleted objects.
    fn compact_loaded(&self, state: &mut State, limits: HistoryLimits) -> Result<(), HistoryError> {
        let path = self.dir.join(LOG_FILE);
        let records = log::load(&path)?;
        let keep = compact::Keep {
            objects: state
                .known
                .values()
                .filter_map(|known| known.blob.as_deref())
                .collect(),
            younger_than: IN_FLIGHT_GRACE,
        };
        // Close the handle so the log can be replaced on every platform, and reopen it whatever
        // the outcome: the old handle may point at a replaced file.
        state.log = None;
        let compacted =
            compact::run_if_due(&self.dir, &self.blobs, &records, limits, &keep, |kept| {
                log::rewrite(&path, kept)
            });
        // When reopening fails, the next append tries again and reports the error.
        let reopened = log::open_append(&path).map(|file| state.log = Some(file));
        if let Some(kept) = compacted? {
            state.files.clear();
            state.turns.clear();
            for record in kept {
                apply_record(state, record);
            }
        }
        Ok(reopened?)
    }

    /// Deletes everything stored for this project. Recording continues afterwards; the next
    /// operation starts a fresh history.
    ///
    /// # Errors
    ///
    /// Returns an error when the history directory cannot be deleted.
    pub fn clear(&self) -> Result<(), HistoryError> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        // Nobody else may be recording. The lock is held until everything is gone.
        let _in_use = match state.in_use.take() {
            Some(in_use) => in_use,
            None => InUse::wait(&self.dir)?,
        };
        state.log = None;
        remove_path(&self.dir)?;
        state.files.clear();
        state.turns.clear();
        state.known.clear();
        state.loaded = false;
        Ok(())
    }

    /// Lets another program record this project. The next operation loads everything again.
    pub fn release(&self) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = State::default();
    }

    /// Bytes this project's history takes on disk.
    pub fn disk_usage(&self) -> u64 {
        dir_size(&self.dir)
    }
}

/// Deletes the history of every project below `data_root`. `open` are the stores in use, which
/// are cleared through their own handle so they keep working.
///
/// # Errors
///
/// Returns the last error when a history cannot be deleted, such as one that another program
/// records just now. The others are gone nevertheless.
pub fn clear_all(data_root: &Path, open: &[Arc<HistoryStore>]) -> Result<(), HistoryError> {
    clear_all_within(in_use::LIMIT, data_root, open)
}

/// Waits up to `limit` for each project that another program records.
pub(super) fn clear_all_within(
    limit: Duration,
    data_root: &Path,
    open: &[Arc<HistoryStore>],
) -> Result<(), HistoryError> {
    let open_dirs: HashSet<&Path> = open.iter().map(|store| store.dir.as_path()).collect();
    let mut cleared = Ok(());
    match fs::read_dir(data_root) {
        Ok(entries) => {
            for entry in entries {
                let path = entry?.path();
                if !open_dirs.contains(path.as_path()) && !in_use::is_lock(&path) {
                    let removed =
                        InUse::wait_for(&path, limit).and_then(|_in_use| Ok(remove_path(&path)?));
                    cleared = removed.and(cleared);
                }
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.into()),
    }
    for store in open {
        cleared = store.clear().and(cleared);
    }
    cleared
}

/// Bytes the history of every project below `data_root` takes on disk.
pub fn total_disk_usage(data_root: &Path) -> u64 {
    dir_size(data_root)
}

fn remove_path(path: &Path) -> io::Result<()> {
    let result = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(err) => Err(err),
    };
    match result {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Total size of the files below `path`, without following symbolic links.
fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.metadata() {
            Ok(meta) if meta.is_dir() => dir_size(&entry.path()),
            Ok(meta) => meta.len(),
            Err(_) => 0,
        })
        .sum()
}
