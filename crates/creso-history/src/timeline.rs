//! Reading a file's history: the version list, version contents, and restoring a version.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::attribution;
use crate::error::HistoryError;
use crate::fsutil::{DiskText, check_protected, checked_path, read_text, write_content};
use crate::merge::line_stats;
use crate::model::{
    Owner, TimelineEntry, TurnInfo, TurnRef, Version, VersionSource, from_ms, to_ms,
};
use crate::patch::unified_patch;
use crate::store::{HistoryStore, Snapshot, observe};

/// Versions of one file whose content could not be read, logged once per listing.
#[derive(Default)]
struct Unreadable {
    count: usize,
    first: Option<HistoryError>,
}

/// Content that could not be read; [`Unreadable`] keeps the reason.
struct Gap;

impl Unreadable {
    fn note(&mut self, text: Result<Option<String>, HistoryError>) -> Result<Option<String>, Gap> {
        match text {
            Ok(text) => Ok(text),
            Err(err) => {
                self.count += 1;
                self.first.get_or_insert(err);
                Err(Gap)
            }
        }
    }

    fn log(self, key: &str) {
        if let Some(err) = self.first {
            tracing::warn!(
                file = key,
                versions = self.count,
                %err,
                "Local history versions could not be read"
            );
        }
    }
}

impl HistoryStore {
    /// Lists up to `limit` versions of `path`, newest first.
    ///
    /// # Errors
    ///
    /// Returns an error when the history cannot be loaded or the path is outside the project.
    pub fn timeline(&self, path: &Path, limit: usize) -> Result<Vec<TimelineEntry>, HistoryError> {
        let (versions, turns, key) = {
            let state = self.lock()?;
            let key = self.key_or_error(&state, path)?;
            let versions = state.files.get(&key).cloned().unwrap_or_default();
            let turns: BTreeMap<TurnRef, TurnInfo> = state
                .turns
                .iter()
                .filter(|(_, info)| info.paths.contains_key(&key))
                .map(|(turn, info)| (turn.clone(), info.clone()))
                .collect();
            (versions, turns, key)
        };
        let start = versions.len().saturating_sub(limit);
        let mut entries = Vec::with_capacity(versions.len() - start);
        let mut unreadable = Unreadable::default();
        let mut previous = start
            .checked_sub(1)
            .and_then(|index| versions.get(index))
            .map(|version| unreadable.note(self.text_of(version)));
        for (index, version) in versions.iter().enumerate().skip(start) {
            let text = unreadable.note(self.text_of(version));
            let stats = match (&previous, &text) {
                (Some(Ok(old)), Ok(new)) if version.continuous => Some(line_stats(
                    old.as_deref().unwrap_or(""),
                    new.as_deref().unwrap_or(""),
                )),
                (None, Ok(new)) if index == 0 => Some(line_stats("", new.as_deref().unwrap_or(""))),
                (_, Err(Gap)) => None,
                (Some(Err(Gap)), _) if version.continuous => None,
                _ => Some((0, 0)),
            };
            let (lines_added, lines_removed) = stats.unwrap_or_default();
            let owner = attribution::owner(&key, version, &turns);
            let owner_label = match &owner {
                Owner::Turn(turn) => turns.get(turn).map(|info| info.label.clone()),
                Owner::Shared(shared) => Some(
                    shared
                        .iter()
                        .filter_map(|turn| turns.get(turn).map(|info| info.label.as_str()))
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .collect::<Vec<_>>()
                        .join(" + "),
                ),
                Owner::Unknown => None,
            };
            entries.push(TimelineEntry {
                version_id: version.id,
                at: from_ms(version.at_ms),
                source: version.source,
                owner,
                owner_label,
                exists: version.blob.is_some(),
                lines_added,
                lines_removed,
                unreadable: stats.is_none(),
            });
            previous = Some(text);
        }
        unreadable.log(&key);
        entries.reverse();
        Ok(entries)
    }

    /// Content of `path` in a version; `None` when the file did not exist then.
    ///
    /// # Errors
    ///
    /// Returns [`HistoryError::MissingVersion`] when the version is unknown or was pruned, and
    /// [`HistoryError::Io`] when its content is damaged or cannot be read.
    pub fn version_text(
        &self,
        path: &Path,
        version_id: u64,
    ) -> Result<Option<String>, HistoryError> {
        let version = {
            let state = self.lock()?;
            let key = self.key_or_error(&state, path)?;
            state
                .files
                .get(&key)
                .and_then(|versions| versions.iter().find(|v| v.id == version_id))
                .cloned()
                .ok_or(HistoryError::MissingVersion)?
        };
        self.text_of(&version)
    }

    /// Patch from a recorded version to the file as it is on disk now.
    ///
    /// # Errors
    ///
    /// Returns an error when the version is missing or the file cannot be read as text.
    pub fn compare_with_current(
        &self,
        path: &Path,
        version_id: u64,
    ) -> Result<String, HistoryError> {
        let old = self.version_text(path, version_id)?;
        let key = {
            let state = self.lock()?;
            self.key_or_error(&state, path)?
        };
        let current = match read_text(&checked_path(&self.root, &key)?, self.max_file_bytes()) {
            DiskText::Missing => None,
            DiskText::Text(text) => Some(text),
            DiskText::Untrackable => {
                return Err(HistoryError::UnsafePath(String::from(
                    "The current file is binary, too large, or not UTF-8 text, so it cannot be compared",
                )));
            }
        };
        Ok(unified_patch(&key, old.as_deref(), current.as_deref()))
    }

    /// Writes a recorded version back to disk (deleting the file if it did not exist then).
    /// Returns the absolute path.
    ///
    /// # Errors
    ///
    /// Returns an error when the version is missing, the file has unsaved editor changes, or the
    /// write fails.
    pub fn restore_version(
        &self,
        path: &Path,
        version_id: u64,
        protected: &BTreeSet<PathBuf>,
    ) -> Result<PathBuf, HistoryError> {
        let target = self.version_text(path, version_id)?;
        let key = {
            let state = self.lock()?;
            self.key_or_error(&state, path)?
        };
        let full = checked_path(&self.root, &key)?;
        check_protected(&full, protected)?;
        let current = read_text(&full, self.max_file_bytes());
        if current.matches(target.as_deref()) {
            return Ok(full);
        }
        write_content(&full, target.as_deref())?;
        let written = target.map_or(DiskText::Missing, DiskText::Text);
        self.note_own_write(&key, &current, &written, VersionSource::Restore)?;
        Ok(full)
    }

    /// Records a write made by CresoEdit itself, so the watcher's echo is not a new version.
    pub(crate) fn note_own_write(
        &self,
        key: &str,
        before: &DiskText,
        after: &DiskText,
        source: VersionSource,
    ) -> Result<(), HistoryError> {
        let before = self.store_content(before)?;
        let Some(Snapshot(after)) = self.store_content(after)? else {
            return Ok(());
        };
        let mut state = self.lock()?;
        // Only continuous when this session already knew the content that was replaced.
        let matches_known = state
            .known
            .get(key)
            .is_some_and(|known| before.as_ref().is_some_and(|before| before.0 == known.blob));
        if !matches_known {
            state.known.remove(key);
        }
        observe(
            &mut state,
            key,
            after,
            to_ms(std::time::SystemTime::now()),
            source,
        )?;
        Ok(())
    }

    pub(crate) fn text_of(&self, version: &Version) -> Result<Option<String>, HistoryError> {
        version
            .blob
            .as_deref()
            .map(|blob| self.blobs.get(blob))
            .transpose()
            .map_err(|err| match err.kind() {
                std::io::ErrorKind::NotFound => HistoryError::MissingVersion,
                _ => HistoryError::Io(err),
            })
    }

    fn key_or_error(
        &self,
        state: &crate::store::State,
        path: &Path,
    ) -> Result<String, HistoryError> {
        self.key_for(state, path).ok_or_else(|| {
            HistoryError::UnsafePath(String::from(
                "This file is outside the project or not tracked by local history",
            ))
        })
    }
}
