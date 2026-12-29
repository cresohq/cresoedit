//! Per-project local history: records every observed file version and which agent turns claimed
//! which files, so single turns can be undone and earlier versions restored.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use sha2::{Digest as _, Sha256};
use tracing::{debug, warn};

use crate::baseline::{GitBaseline, retain_unignored_plain};
use crate::blobs::BlobStore;
use crate::compact;
use crate::error::HistoryError;
use crate::fsutil::{DiskText, is_untracked_key, read_text, relative_key};
use crate::in_use::InUse;
use crate::log::{self, Record};
use crate::model::{ClaimSpan, TurnInfo, TurnRef, Version, VersionSource, to_ms};
use crate::takeover::changed_since;

const LOG_FILE: &str = "log.jsonl";
/// Dirty files beyond this count are not read while seeding (they stay "unknown").
const MAX_SEED_FILES: usize = 4_000;

/// Retention and size limits of a project's local history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryLimits {
    /// Versions and turns older than this are dropped.
    pub max_age: Duration,
    /// Compressed content beyond this size is dropped, oldest first.
    pub max_total_bytes: u64,
    /// Larger files are not recorded.
    pub max_file_bytes: u64,
}

impl Default for HistoryLimits {
    fn default() -> Self {
        Self {
            max_age: Duration::from_hours(14 * 24),
            max_total_bytes: 512 * 1024 * 1024,
            max_file_bytes: 2 * 1024 * 1024,
        }
    }
}

impl From<&creso_core::LocalHistorySettings> for HistoryLimits {
    fn from(settings: &creso_core::LocalHistorySettings) -> Self {
        Self {
            max_age: settings.max_age(),
            max_total_bytes: settings.max_total_bytes(),
            ..Self::default()
        }
    }
}

/// The folder that holds the history of every project.
#[must_use]
pub fn data_root() -> PathBuf {
    creso_core::app_data_dir().join("history")
}

/// Stored content of a path: an object ID, or `None` when the file does not exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Snapshot(pub(crate) Option<String>);

/// Content this session knows to be on disk for a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Known {
    pub(crate) blob: Option<String>,
    /// Whether a version with this content was written in this session.
    pub(crate) logged: bool,
}

#[derive(Debug, Default)]
pub(crate) struct State {
    loaded: bool,
    seeded: bool,
    /// Until when changes may have been missed in this session.
    pub(crate) recording_since: Option<SystemTime>,
    /// Files that were checked for changes nobody recorded.
    pub(crate) checked: HashSet<(TurnRef, String)>,
    /// Claims from before the session knew the files, to check once it does.
    pub(crate) early: Vec<(TurnRef, SystemTime, Vec<PathBuf>)>,
    /// Keeps every other program from recording.
    pub(crate) in_use: Option<InUse>,
    pub(crate) canonical_root: PathBuf,
    next_id: u64,
    pub(crate) files: HashMap<String, Vec<Version>>,
    pub(crate) turns: BTreeMap<TurnRef, TurnInfo>,
    pub(crate) known: HashMap<String, Known>,
    pub(crate) baseline: Option<Arc<GitBaseline>>,
    /// Append handle of the log; `None` on a loaded store only after reopening it failed.
    log: Option<File>,
    log_path: PathBuf,
}

/// Local file history of one project. All methods perform blocking I/O and must run on a
/// background thread. The store is shared by every window showing the project.
#[derive(Debug)]
pub struct HistoryStore {
    pub(crate) root: PathBuf,
    pub(crate) dir: PathBuf,
    limits: Mutex<HistoryLimits>,
    pub(crate) blobs: BlobStore,
    state: Mutex<State>,
}

impl HistoryStore {
    /// Creates the store handle for `root`, keeping its data below `data_root`. No I/O happens
    /// until the first operation.
    pub fn new(root: &Path, data_root: &Path, limits: HistoryLimits) -> Self {
        let digest = hex::encode(Sha256::digest(root.to_string_lossy().as_bytes()));
        let dir = data_root.join(digest.get(..16).unwrap_or(&digest));
        Self {
            root: root.to_path_buf(),
            blobs: BlobStore::new(&dir),
            dir,
            limits: Mutex::new(limits),
            state: Mutex::new(State::default()),
        }
    }

    /// Moves the history of a project whose folder was renamed. Blocking; no open store may
    /// record into it meanwhile.
    ///
    /// # Errors
    ///
    /// Returns an error when the history cannot be moved.
    pub fn follow_folder_move(
        data_root: &Path,
        moved: &creso_core::FolderMove,
    ) -> Result<(), HistoryError> {
        let dir = |root| Self::new(root, data_root, HistoryLimits::default()).dir;
        creso_core::move_stored_data(&dir(moved.from()), &dir(moved.to()))?;
        Ok(())
    }

    /// Project root this history belongs to.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Limits in effect now (see [`Self::apply_limits`]).
    fn limits(&self) -> HistoryLimits {
        *self.limits.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn max_file_bytes(&self) -> u64 {
        self.limits().max_file_bytes
    }

    pub(crate) fn lock(&self) -> Result<MutexGuard<'_, State>, HistoryError> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !state.loaded {
            self.load(&mut state)?;
        }
        Ok(state)
    }

    fn load(&self, state: &mut State) -> Result<(), HistoryError> {
        creso_core::private_file::create_private_dir(&self.dir)?;
        state.in_use = Some(InUse::wait(&self.dir)?);
        let _ = fs::write(
            self.dir.join("root.txt"),
            self.root.to_string_lossy().as_bytes(),
        );
        let path = self.dir.join(LOG_FILE);
        let mut records = log::load(&path)?;
        let limits = self.limits();
        if let Some(kept) = compact::run_if_due(
            &self.dir,
            &self.blobs,
            &records,
            limits,
            &compact::Keep::default(),
            |kept| log::rewrite(&path, kept),
        )? {
            records = kept;
        }
        let log = log::open_append(&path)?;
        for record in records {
            apply_record(state, record);
        }
        state.canonical_root = self
            .root
            .canonicalize()
            .unwrap_or_else(|_| self.root.clone());
        state.log = Some(log);
        state.log_path = path;
        state.loaded = true;
        Ok(())
    }

    /// Captures what is on disk now so later changes can be undone. Runs once per session.
    ///
    /// # Errors
    ///
    /// Returns an error when the history cannot be loaded or written.
    pub fn start_session(&self) -> Result<(), HistoryError> {
        if self.lock()?.seeded {
            return Ok(());
        }
        self.seed()
    }

    /// Forgets what this session knew about file contents and seeds again. Use after the file
    /// watcher lost events, so missed changes are never mistaken for agent edits.
    ///
    /// # Errors
    ///
    /// Returns an error when the history cannot be loaded or written.
    pub fn resync(&self) -> Result<(), HistoryError> {
        self.lock()?.known.clear();
        self.seed()
    }

    fn seed(&self) -> Result<(), HistoryError> {
        let baseline = GitBaseline::capture(&self.root).map(Arc::new);
        let mut seeded = Vec::new();
        if let Some(baseline) = &baseline {
            for key in baseline
                .dirty_paths()
                .filter(|key| !is_untracked_key(key))
                .take(MAX_SEED_FILES)
            {
                let text = read_text(&self.root.join(key), self.max_file_bytes());
                if let Some(blob) = self.store_content(&text)? {
                    seeded.push((key.to_owned(), blob));
                }
            }
        }
        let mut state = self.lock()?;
        for (key, Snapshot(blob)) in seeded {
            state.known.entry(key).or_insert(Known {
                blob,
                logged: false,
            });
        }
        state.baseline = baseline;
        state.seeded = true;
        state.recording_since = Some(SystemTime::now());
        state.checked.clear();
        let early = std::mem::take(&mut state.early);
        drop(state);
        for (turn, started, paths) in early {
            self.check_missed(&turn, started, &paths)?;
        }
        Ok(())
    }

    /// Stores text content. Returns `None` for content local history cannot track.
    pub(crate) fn store_content(&self, text: &DiskText) -> Result<Option<Snapshot>, HistoryError> {
        Ok(match text {
            DiskText::Missing => Some(Snapshot(None)),
            DiskText::Text(text) => Some(Snapshot(Some(self.blobs.put(text)?))),
            DiskText::Untrackable => None,
        })
    }

    /// Converts absolute or project-relative paths into history keys.
    pub(crate) fn key_for(&self, state: &State, path: &Path) -> Option<String> {
        relative_key(&[&self.root, &state.canonical_root], path)
            .filter(|key| !is_untracked_key(key))
    }

    /// Records the current content of files reported by the file watcher.
    ///
    /// Returns the number of new versions.
    ///
    /// # Errors
    ///
    /// Returns an error when the history cannot be loaded or written.
    pub fn record_changes(&self, changes: &[(PathBuf, SystemTime)]) -> Result<usize, HistoryError> {
        let (mut keys, times, baseline) = {
            let state = self.lock()?;
            let mut times: HashMap<String, u64> = HashMap::new();
            for (path, at) in changes {
                if let Some(key) = self.key_for(&state, path) {
                    let at = to_ms(*at);
                    times
                        .entry(key)
                        .and_modify(|t| *t = (*t).max(at))
                        .or_insert(at);
                }
            }
            let keys: Vec<String> = times.keys().cloned().collect();
            (keys, times, state.baseline.clone())
        };
        match &baseline {
            Some(baseline) => baseline.retain_unignored(&mut keys),
            None => retain_unignored_plain(&self.root, &mut keys),
        }
        let mut observed = Vec::with_capacity(keys.len());
        for key in keys {
            let text = read_text(&self.root.join(&key), self.max_file_bytes());
            observed.push((key, self.store_content(&text)?));
        }
        // Earlier content of files this session has not seen yet (read from Git, off the lock).
        let unknown: Vec<String> = {
            let state = self.lock()?;
            observed
                .iter()
                .filter(|(key, blob)| blob.is_some() && !state.known.contains_key(key))
                .map(|(key, _)| key.clone())
                .collect()
        };
        let mut earlier = HashMap::new();
        if let Some(baseline) = &baseline {
            for key in unknown {
                if let Some(text) = baseline.content(&key, self.max_file_bytes())
                    && let Some(blob) = self.store_content(&text)?
                {
                    earlier.insert(key, blob);
                }
            }
        }
        let mut state = self.lock()?;
        let mut recorded = 0;
        for (key, blob) in observed {
            let at_ms = times.get(&key).copied().unwrap_or_default();
            let Some(Snapshot(blob)) = blob else {
                state.known.remove(&key);
                continue;
            };
            if !state.known.contains_key(&key)
                && let Some(Snapshot(earlier)) = earlier.remove(&key)
            {
                state.known.insert(
                    key.clone(),
                    Known {
                        blob: earlier,
                        logged: false,
                    },
                );
            }
            recorded += observe(&mut state, &key, blob, at_ms, VersionSource::Disk)?;
        }
        Ok(recorded)
    }

    /// Notes that an agent turn announced edits to `paths`.
    ///
    /// # Errors
    ///
    /// Returns an error when the history cannot be loaded or written.
    pub fn record_claim(
        &self,
        turn: &TurnRef,
        label: &str,
        started: SystemTime,
        at: SystemTime,
        paths: &[PathBuf],
    ) -> Result<(), HistoryError> {
        let (keys, capture) = {
            let state = self.lock()?;
            let keys: Vec<String> = paths
                .iter()
                .filter_map(|path| self.key_for(&state, path))
                .collect();
            // Without Git there is no other source for the content before this edit.
            let capture: Vec<String> = if state.baseline.is_none() {
                keys.iter()
                    .filter(|key| !state.known.contains_key(*key))
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            };
            (keys, capture)
        };
        let mut captured = Vec::new();
        for key in capture {
            // Changed by the turn already: this is not the content before it.
            if changed_since(&self.root.join(&key), started) {
                continue;
            }
            let text = read_text(&self.root.join(&key), self.max_file_bytes());
            if let Some(blob) = self.store_content(&text)? {
                captured.push((key, blob));
            }
        }
        let mut state = self.lock()?;
        for (key, Snapshot(blob)) in captured {
            state.known.entry(key).or_insert(Known {
                blob,
                logged: false,
            });
        }
        let (start, at) = (to_ms(started), to_ms(at));
        for key in keys {
            let last = state
                .turns
                .get(turn)
                .and_then(|info| info.paths.get(&key))
                .map(|span| span.last_ms);
            // Repeated tool-call updates only matter when they extend the claim span.
            if last.is_some_and(|last| at <= last) {
                continue;
            }
            let record = Record::Claim {
                chat: turn.chat_id.clone(),
                prompt: turn.prompt_id,
                label: label.to_owned(),
                start,
                t: at,
                p: key,
            };
            append(&mut state, &record)?;
            apply_record(&mut state, record);
        }
        drop(state);
        self.check_missed(turn, started, paths)
    }

    /// Marks an agent turn as finished.
    ///
    /// # Errors
    ///
    /// Returns an error when the history cannot be loaded or written.
    pub fn record_turn_end(&self, turn: &TurnRef, at: SystemTime) -> Result<(), HistoryError> {
        let mut state = self.lock()?;
        if !state.turns.contains_key(turn) {
            return Ok(());
        }
        let record = Record::End {
            chat: turn.chat_id.clone(),
            prompt: turn.prompt_id,
            t: to_ms(at),
        };
        append(&mut state, &record)?;
        apply_record(&mut state, record);
        Ok(())
    }

    /// Absolute path of a history key.
    pub(crate) fn absolute(&self, key: &str) -> PathBuf {
        self.root.join(key)
    }
}

/// Records `blob` as the content of `key`, returning the number of versions written.
pub(crate) fn observe(
    state: &mut State,
    key: &str,
    blob: Option<String>,
    at_ms: u64,
    source: VersionSource,
) -> Result<usize, HistoryError> {
    let last_stored = state
        .files
        .get(key)
        .and_then(|versions| versions.last())
        .map(|version| version.blob.clone());
    let mut written = 0;
    match state.known.get(key).cloned() {
        Some(previous) if previous.blob == blob => {}
        Some(previous) => {
            if !previous.logged && last_stored.as_ref() != Some(&previous.blob) {
                let at = at_ms.saturating_sub(1);
                push_version(
                    state,
                    key,
                    at,
                    previous.blob,
                    VersionSource::Baseline,
                    false,
                )?;
                written += 1;
            }
            push_version(state, key, at_ms, blob.clone(), source, true)?;
            written += 1;
        }
        None if last_stored.as_ref() == Some(&blob) => {}
        None => {
            push_version(state, key, at_ms, blob.clone(), source, false)?;
            written += 1;
        }
    }
    state
        .known
        .insert(key.to_owned(), Known { blob, logged: true });
    Ok(written)
}

pub(crate) fn push_version(
    state: &mut State,
    key: &str,
    at_ms: u64,
    blob: Option<String>,
    source: VersionSource,
    continuous: bool,
) -> Result<(), HistoryError> {
    let id = state.next_id;
    state.next_id += 1;
    let record = Record::Version {
        id,
        p: key.to_owned(),
        t: at_ms,
        b: blob,
        s: source,
        c: continuous,
    };
    append(state, &record)?;
    apply_record(state, record);
    Ok(())
}

/// Appends `record` to the log of a loaded store, reopening the log first when an earlier
/// failure left it closed. Never drops a record silently.
pub(crate) fn append(state: &mut State, record: &Record) -> Result<(), HistoryError> {
    if !state.loaded {
        return Ok(());
    }
    let file = match &mut state.log {
        Some(file) => file,
        log @ None => match log::open_append(&state.log_path) {
            Ok(file) => log.insert(file),
            Err(err) => {
                warn!(?err, "Could not reopen the local history log");
                return Err(err.into());
            }
        },
    };
    if let Err(err) = log::append(file, record) {
        warn!(?err, "Could not append to the local history log");
        return Err(err.into());
    }
    Ok(())
}

pub(crate) fn apply_record(state: &mut State, record: Record) {
    match record {
        Record::Version { id, p, t, b, s, c } => {
            state.next_id = state.next_id.max(id + 1);
            state.files.entry(p).or_default().push(Version {
                id,
                at_ms: t,
                blob: b,
                source: s,
                continuous: c,
            });
        }
        Record::Claim {
            chat,
            prompt,
            label,
            start,
            t,
            p,
        } => {
            let info = state
                .turns
                .entry(TurnRef {
                    chat_id: chat,
                    prompt_id: prompt,
                })
                .or_insert_with(|| TurnInfo {
                    label: label.clone(),
                    started_ms: start,
                    ended_ms: None,
                    paths: BTreeMap::new(),
                    missed: BTreeSet::new(),
                });
            info.label = label;
            info.started_ms = info.started_ms.min(start);
            let span = info.paths.entry(p).or_insert(ClaimSpan {
                first_ms: t,
                last_ms: t,
            });
            span.first_ms = span.first_ms.min(t);
            span.last_ms = span.last_ms.max(t);
        }
        Record::Missed { chat, prompt, p } => {
            let turn = TurnRef {
                chat_id: chat,
                prompt_id: prompt,
            };
            if let Some(info) = state.turns.get_mut(&turn) {
                info.missed.insert(p);
            }
        }
        Record::End { chat, prompt, t } => {
            let turn = TurnRef {
                chat_id: chat,
                prompt_id: prompt,
            };
            if let Some(info) = state.turns.get_mut(&turn) {
                info.ended_ms = Some(t);
            } else {
                debug!("Ignoring the end of an unknown turn");
            }
        }
    }
}

mod maintenance;
pub use maintenance::{clear_all, total_disk_usage};
#[cfg(test)]
mod tests;
