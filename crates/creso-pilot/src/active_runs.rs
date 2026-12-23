//! Issues a CresoEdit process works on, recorded on disk so a crash does not lose them.
//!
//! Every process that runs issues of a project keeps its own record in the project's
//! `active-runs/` folder: `<process>.json` lists the runs in flight, and the process holds a lock
//! on `<process>.lock` for as long as it lives. The operating system releases that lock however
//! the process ends, so a record whose lock is free names issues that were left behind, and one
//! whose lock is held belongs to a CresoEdit that still works on them.
//!
//! A record also keeps which GitHub event set `agent:working` for the run. When the label was
//! set again since (another machine or a chat took the issue), the event differs and the issue
//! is not touched ([`plan_return`]).

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use creso_github::{IssueState, IssueSummary};
use serde::{Deserialize, Serialize};

use crate::store::{PilotStore, StoreError, read_json, write_json};
use crate::{IssueResult, ResumePoint, WORKING_LABEL};

const RECORDS_DIR: &str = "active-runs";

/// Serializes changes to records of ended processes within this process.
static ENDED_LOCK: Mutex<()> = Mutex::new(());

/// One issue in flight, as recorded on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveRun {
    /// Issue number.
    pub issue: u64,
    /// Issue title.
    pub title: String,
    /// Issue link.
    #[serde(default)]
    pub url: String,
    /// Unix time when work on the issue started.
    #[serde(default)]
    pub started_at: u64,
    /// GitHub event that set [`WORKING_LABEL`] for this run, once known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labeling: Option<String>,
    /// Where the issue continues when it is worked on again (`None`: no agent worked yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<ResumePoint>,
}

/// This process's record of the runs of one project. Its methods block: call them off the UI
/// thread. Nothing is created on disk before the first run.
#[derive(Debug)]
pub struct RunJournal {
    dir: PathBuf,
    state: Mutex<JournalState>,
}

#[derive(Debug, Default)]
struct JournalState {
    owner: Option<Owner>,
    /// Number of the newest saved snapshot.
    version: u64,
    runs: Vec<ActiveRun>,
    labelings: BTreeMap<u64, String>,
}

/// The files of this process; the lock is held until the process ends.
#[derive(Debug)]
struct Owner {
    record: PathBuf,
    _lock: File,
}

impl RunJournal {
    /// The record of this process for the project of `store`.
    pub fn new(store: &PilotStore) -> Self {
        Self {
            dir: store.dir().join(RECORDS_DIR),
            state: Mutex::default(),
        }
    }

    /// Replaces the recorded runs. Snapshots carry a rising `version`: one that arrives after a
    /// newer one is ignored, so saves may run in any order.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when writing fails.
    pub fn save(&self, version: u64, runs: Vec<ActiveRun>) -> Result<(), StoreError> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if version <= state.version {
            return Ok(());
        }
        state.version = version;
        state
            .labelings
            .retain(|issue, _| runs.iter().any(|run| run.issue == *issue));
        state.runs = runs;
        self.write(&mut state)
    }

    /// Records which GitHub event set [`WORKING_LABEL`] on the active `issue`.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when writing fails.
    pub fn set_labeling(&self, issue: u64, event: String) -> Result<(), StoreError> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !state.runs.iter().any(|run| run.issue == issue) {
            return Ok(());
        }
        state.labelings.insert(issue, event);
        self.write(&mut state)
    }

    fn write(&self, state: &mut JournalState) -> Result<(), StoreError> {
        let JournalState {
            owner,
            runs,
            labelings,
            ..
        } = state;
        for run in runs.iter_mut() {
            run.labeling = labelings.get(&run.issue).cloned();
        }
        if owner.is_none() && runs.is_empty() {
            return Ok(());
        }
        let owner = match owner {
            Some(owner) => owner,
            None => owner.insert(Owner::create(&self.dir)?),
        };
        // Also when no run is left: the file is removed with its lock once this process ended.
        write_json(&owner.record, runs)
    }
}

impl Owner {
    fn create(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let record = dir.join(format!("{}-{nanos}.json", std::process::id()));
        let lock = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(lock_path(&record))?;
        // Locked before the record exists, so nobody sees an unlocked record of a live process.
        lock.try_lock()?;
        Ok(Self {
            record,
            _lock: lock,
        })
    }
}

fn lock_path(record: &Path) -> PathBuf {
    record.with_extension("lock")
}

/// The lock of `record` when the process that wrote it has ended.
///
/// Held by the caller meanwhile, so another CresoEdit does not change the record too. `None`
/// while that process runs, or when it cannot be told.
fn ended(record: &Path) -> Option<File> {
    // The lock always exists before the record: created here only when someone deleted it.
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path(record));
    let locked = lock
        .map_err(TryLockError::Error)
        .and_then(|lock| lock.try_lock().map(|()| lock));
    match locked {
        Ok(lock) => Some(lock),
        Err(TryLockError::WouldBlock) => None,
        Err(TryLockError::Error(err)) => {
            tracing::warn!(%err, "Could not check the lock of a Pilot run record");
            None
        }
    }
}

impl PilotStore {
    /// Issues a CresoEdit of this computer was working on when it ended, oldest first.
    ///
    /// Issues whose result was still recorded are finished and left out.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the records cannot be listed.
    pub fn load_left_behind(&self) -> Result<Vec<ActiveRun>, StoreError> {
        // Unreadable results only list a finished issue too: putting it back checks its label.
        let mut results = self.load_results().unwrap_or_default();
        results.extend(self.load_archive().unwrap_or_default());
        let mut found: BTreeMap<u64, ActiveRun> = BTreeMap::new();
        self.edit_ended_records(|runs| {
            runs.retain(|run| !is_finished(run, &results));
            for run in runs.iter() {
                let newer = found
                    .get(&run.issue)
                    .is_none_or(|known| known.started_at < run.started_at);
                if newer {
                    found.insert(run.issue, run.clone());
                }
            }
        })?;
        let mut runs: Vec<ActiveRun> = found.into_values().collect();
        runs.sort_by_key(|run| (run.started_at, run.issue));
        Ok(runs)
    }

    /// Drops `issue` from the records of ended processes (it is queued again, or not ours).
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the records cannot be listed.
    pub fn forget_left_behind(&self, issue: u64) -> Result<(), StoreError> {
        self.edit_ended_records(|runs| runs.retain(|run| run.issue != issue))
    }

    /// Calls `edit` with the runs of every ended process and saves what it changed. A record
    /// that cannot be read or changed does not keep the others from being used.
    fn edit_ended_records(
        &self,
        mut edit: impl FnMut(&mut Vec<ActiveRun>),
    ) -> Result<(), StoreError> {
        let _guard = ENDED_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let entries = match fs::read_dir(self.dir().join(RECORDS_DIR)) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err.into()),
        };
        for entry in entries {
            let record = entry?.path();
            if record.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            if let Some(lock) = ended(&record)
                && let Err(err) = edit_record(&record, lock, &mut edit)
            {
                tracing::warn!(%err, "Could not update a Pilot run record");
            }
        }
        Ok(())
    }
}

/// Edits the record of an ended process, whose `lock` is held. One without runs is removed.
fn edit_record(
    record: &Path,
    lock: File,
    edit: &mut impl FnMut(&mut Vec<ActiveRun>),
) -> Result<(), StoreError> {
    let saved: Vec<ActiveRun> = read_json(record)?.unwrap_or_default();
    let mut runs = saved.clone();
    edit(&mut runs);
    if runs.is_empty() {
        match fs::remove_file(record) {
            // Another CresoEdit removed it just now.
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err.into()),
            _ => {}
        }
        // Windows removes a file only once nobody has it open.
        drop(lock);
        let _ = fs::remove_file(lock_path(record));
    } else if runs != saved {
        write_json(record, &runs)?;
    }
    Ok(())
}

/// Whether the run ended with a result (CresoEdit ended before it dropped the run's record).
fn is_finished(run: &ActiveRun, results: &[IssueResult]) -> bool {
    results
        .iter()
        .filter(|result| result.issue == run.issue)
        .any(|result| result.finished_at >= run.started_at)
}

/// What happens when the user puts an issue that was left behind back in the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReturnPlan {
    /// The issue is still labeled by the run that was left behind: queue it.
    Requeue,
    /// Closed, or no longer labeled as being worked on: nothing to give back.
    Settled,
    /// The label was set again since: another machine or chat works on the issue.
    TakenOver,
    /// CresoEdit ended before it knew which event set the label, so it may be someone else's.
    Unknown,
}

/// Decides whether `run` may be put back, from the `issue` as it is on GitHub now and the event
/// that set [`WORKING_LABEL`] on it (`labeling`).
pub fn plan_return(run: &ActiveRun, issue: &IssueSummary, labeling: Option<&str>) -> ReturnPlan {
    if issue.state == IssueState::Closed || !issue.has_label(WORKING_LABEL) {
        return ReturnPlan::Settled;
    }
    match (run.labeling.as_deref(), labeling) {
        (Some(ours), Some(now)) if ours == now => ReturnPlan::Requeue,
        (Some(_), Some(_)) => ReturnPlan::TakenOver,
        _ => ReturnPlan::Unknown,
    }
}

#[cfg(test)]
mod tests;
