//! Another program recorded the project until now, and agents went on in between.
//!
//! A change that nobody saw must not be missing silently when its turn is undone. So the first
//! time a turn that is older than this session claims a file, the file is compared with the last
//! recorded version: the change is recorded with the time the file has, or noted as missed.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::attribution::GRACE_MS;
use crate::error::HistoryError;
use crate::fsutil::read_text;
use crate::log::Record;
use crate::model::{TurnRef, VersionSource, to_ms};
use crate::store::{HistoryStore, Known, Snapshot, State, append, apply_record, push_version};

/// The clock files get their times from may be this much behind.
const CLOCK_STEP: Duration = Duration::from_millis(20);

/// Whether a file changed after `started`.
pub(crate) fn changed_since(path: &Path, started: SystemTime) -> bool {
    changed_at(path).is_some_and(|changed| changed + CLOCK_STEP >= started)
}

/// When the content of a file changed last, which no program can set back.
fn changed_at(path: &Path) -> Option<SystemTime> {
    let meta = fs::symlink_metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        use std::time::UNIX_EPOCH;
        let seconds = u64::try_from(meta.ctime()).ok()?;
        let nanos = u32::try_from(meta.ctime_nsec()).unwrap_or_default();
        let changed = UNIX_EPOCH.checked_add(Duration::new(seconds, nanos))?;
        Some(modified.max(changed))
    }
    #[cfg(not(unix))]
    Some(modified)
}

impl HistoryStore {
    /// Looks for changes of `turn` in `paths` that were made before this session recorded.
    pub(crate) fn check_missed(
        &self,
        turn: &TurnRef,
        started: SystemTime,
        paths: &[PathBuf],
    ) -> Result<(), HistoryError> {
        let keys: Vec<String> = {
            let mut state = self.lock()?;
            let state = &mut *state;
            let Some(since) = state.recording_since else {
                let paths = paths.to_vec();
                state.early.push((turn.clone(), started, paths));
                return Ok(());
            };
            if started >= since {
                return Ok(());
            }
            let keys = paths.iter().filter_map(|path| self.key_for(state, path));
            let keys: Vec<String> = keys.collect();
            keys.into_iter()
                .filter(|key| state.checked.insert((turn.clone(), key.clone())))
                .collect()
        };
        for key in keys {
            let path = self.absolute(&key);
            let changed = changed_at(&path);
            let content = self.store_content(&read_text(&path, self.max_file_bytes()))?;
            let Some(Snapshot(blob)) = content else {
                continue;
            };
            let mut state = self.lock()?;
            // A file that is gone says nothing about when.
            let changed = changed.unwrap_or_else(|| started.max(SystemTime::now()));
            let since = state.recording_since;
            if changed + CLOCK_STEP < started
                || since.is_some_and(|since| blob.is_some() && changed >= since)
            {
                continue;
            }
            self.catch_up(&mut state, turn, started, &key, blob, changed)?;
        }
        Ok(())
    }

    fn catch_up(
        &self,
        state: &mut State,
        turn: &TurnRef,
        started: SystemTime,
        key: &str,
        blob: Option<String>,
        changed: SystemTime,
    ) -> Result<(), HistoryError> {
        let last = state.files.get(key).and_then(|versions| versions.last());
        let last = last.map(|last| (last.blob.clone(), last.at_ms));
        if last.as_ref().is_some_and(|(last, _)| *last == blob) {
            return Ok(());
        }
        // The earlier content is still in Git: the watcher reports the change, or there is none.
        let clean = |baseline: &crate::baseline::GitBaseline| {
            baseline.content(key, self.max_file_bytes()).is_some()
        };
        if last.is_none()
            && !state.known.contains_key(key)
            && (blob.is_none() || state.baseline.as_deref().is_some_and(clean))
        {
            return Ok(());
        }
        let recorded_until = last
            .map(|(_, at)| at)
            .filter(|at| *at >= to_ms(started))
            .filter(|at| {
                let claims = state.turns.iter().filter(|(_, info)| {
                    info.paths
                        .get(key)
                        .is_some_and(|span| span.last_ms.saturating_add(GRACE_MS) >= *at)
                });
                claims.map(|(other, _)| other).eq([turn])
            });
        if recorded_until.is_some() {
            // Recorded from the start of the turn on, and only this turn worked on it since.
            let at = to_ms(changed);
            push_version(state, key, at, blob.clone(), VersionSource::Disk, true)?;
            let known = Known { blob, logged: true };
            state.known.insert(key.to_owned(), known);
            return Ok(());
        }
        let record = Record::Missed {
            chat: turn.chat_id.clone(),
            prompt: turn.prompt_id,
            p: key.to_owned(),
        };
        append(state, &record)?;
        apply_record(state, record);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
