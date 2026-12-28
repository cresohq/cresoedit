//! Per-project storage under CresoEdit's app data (never inside the repository).
//!
//! `<app_support>/pilot/<folder>-<hash>/` holds `settings.json`, `workflow.md` (an edited
//! workflow prompt), `manual-tests.md`, `results.json`, `results-archive.json` (archived
//! results), `github.json` (PR view preferences), `routines.json` and `routine-worktrees/` (see
//! [`crate::routine`]), `resume.json` (runs that continue on the next Play, see [`crate::resume`]),
//! `active-runs/` (issues each running CresoEdit works on, see [`mod@crate::active_runs`]), and
//! `worktrees/`.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use creso_agents::ProviderId;
use creso_github::MergeMethod;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::archive::{ArchiveOp, apply_archive_op};
use crate::{ManualTestList, PilotSettings};

/// Results kept in `results.json`.
pub const MAX_RESULTS: usize = 50;

const RESULTS_FILE: &str = "results.json";
const ARCHIVE_FILE: &str = "results-archive.json";

/// Serializes read-modify-write of the results files (a run finishing while the user archives).
static RESULTS_LOCK: Mutex<()> = Mutex::new(());
/// Serializes read-modify-write of `manual-tests.md`.
static MANUAL_TESTS_LOCK: Mutex<()> = Mutex::new(());
/// Windows may briefly report a missing settings file during replacement. Coordinate
/// independent store handles so a concurrent load cannot fall back to defaults.
#[cfg(windows)]
static SETTINGS_LOCK: Mutex<()> = Mutex::new(());

/// Storage failure.
#[derive(Debug, Error)]
pub enum StoreError {
    /// File system error.
    #[error("could not access Pilot data: {0}")]
    Io(#[from] io::Error),
    /// Corrupt JSON.
    #[error("could not read Pilot data: {0}")]
    Json(#[from] serde_json::Error),
}

/// How an issue ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResultKind {
    /// Merged into the base branch.
    Merged,
    /// Pull request open.
    PrOpen,
    /// Blocked with a question.
    Blocked,
    /// Failed.
    Failed,
}

impl ResultKind {
    /// Label for lists and notifications.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Merged => "Merged",
            Self::PrOpen => "PR open",
            Self::Blocked => "Blocked",
            Self::Failed => "Failed",
        }
    }
}

/// One finished issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueResult {
    /// Issue number.
    pub issue: u64,
    /// Issue title.
    pub title: String,
    /// Outcome.
    pub kind: ResultKind,
    /// PR, commit, or issue link.
    #[serde(default)]
    pub url: Option<String>,
    /// Short explanation (failure reason, PR number, …).
    #[serde(default)]
    pub detail: String,
    /// Provider that finished the issue.
    #[serde(default)]
    pub provider: Option<ProviderId>,
    /// Unix time when the issue ended.
    #[serde(default)]
    pub finished_at: u64,
    /// Chat of the agent's last run, continued when the issue is retried.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct GithubPrefs {
    merge_method: Option<MergeMethod>,
}

/// Handle to one project's Pilot folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PilotStore {
    dir: PathBuf,
}

impl PilotStore {
    /// Store for `project` under the app's Pilot folder (in the state directory on Linux).
    pub fn for_project(project: &Path) -> Self {
        Self::in_base(&creso_core::paths::pilot_dir(), project)
    }

    /// Store for `project` under `base` (tests).
    pub fn in_base(base: &Path, project: &Path) -> Self {
        let digest = Sha256::digest(project.to_string_lossy().as_bytes());
        let hash = digest.iter().take(6).fold(String::new(), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        });
        let name: String = project
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .take(40)
            .collect();
        Self {
            dir: base.join(format!("{name}-{hash}")),
        }
    }

    /// Moves the Pilot folder of a project whose folder was renamed from the store `from`
    /// to this one. Returns whether there was anything to move. Blocking.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the folder cannot be moved.
    pub fn take_over(&self, from: &Self) -> Result<bool, StoreError> {
        Ok(creso_core::move_stored_data(&from.dir, &self.dir)?)
    }

    /// The project's Pilot folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Folder that holds issue worktrees.
    pub fn worktrees_dir(&self) -> PathBuf {
        self.dir.join("worktrees")
    }

    /// Folder that holds worktrees where agents fix pull requests (`pr-<number>`).
    pub fn pr_worktrees_dir(&self) -> PathBuf {
        self.dir.join("pr-worktrees")
    }

    /// The edited workflow prompt (absent = built-in default).
    pub fn workflow_path(&self) -> PathBuf {
        self.dir.join("workflow.md")
    }

    /// Edited workflow prompt, or `None` for the built-in default (missing or empty file).
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the file exists but cannot be read.
    pub fn load_workflow(&self) -> Result<Option<String>, StoreError> {
        match fs::read_to_string(self.workflow_path()) {
            Ok(text) if text.trim().is_empty() => Ok(None),
            Ok(text) => Ok(Some(text)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    /// Creates `workflow.md` with the built-in default if it does not exist yet, so it can be
    /// edited, and returns its path.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when writing fails.
    pub fn ensure_workflow_file(&self) -> Result<PathBuf, StoreError> {
        let path = self.workflow_path();
        if !path.exists() {
            write_atomic(&path, crate::DEFAULT_WORKFLOW.as_bytes())?;
        }
        Ok(path)
    }

    /// Goes back to the built-in workflow by removing `workflow.md`.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the file exists but cannot be removed.
    pub fn reset_workflow(&self) -> Result<(), StoreError> {
        match fs::remove_file(self.workflow_path()) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err.into()),
            _ => Ok(()),
        }
    }

    /// The manual test list file.
    pub fn manual_tests_path(&self) -> PathBuf {
        self.dir.join("manual-tests.md")
    }

    /// Loads settings; `None` when the project never saved Pilot settings.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the file exists but cannot be read.
    pub fn load_settings(&self) -> Result<Option<PilotSettings>, StoreError> {
        #[cfg(windows)]
        let _guard = SETTINGS_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        read_json(&self.dir.join("settings.json"))
    }

    /// Saves settings.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when writing fails.
    pub fn save_settings(&self, settings: &PilotSettings) -> Result<(), StoreError> {
        #[cfg(windows)]
        let _guard = SETTINGS_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        write_json(&self.dir.join("settings.json"), settings)
    }

    /// Loads the manual test list (empty when missing).
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the file exists but cannot be read.
    pub fn load_manual_tests(&self) -> Result<ManualTestList, StoreError> {
        match fs::read_to_string(self.manual_tests_path()) {
            Ok(text) => Ok(ManualTestList::parse(&text)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(ManualTestList::default()),
            Err(err) => Err(err.into()),
        }
    }

    /// Saves the manual test list.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when writing fails.
    pub fn save_manual_tests(&self, list: &ManualTestList) -> Result<(), StoreError> {
        write_atomic(&self.manual_tests_path(), list.render().as_bytes())
    }

    /// Applies `op` to the file's current contents and saves it.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when reading or writing fails.
    pub fn update_manual_tests(
        &self,
        op: &crate::manual_tests::ManualTestOp,
    ) -> Result<ManualTestList, StoreError> {
        let _guard = MANUAL_TESTS_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut list = self.load_manual_tests()?;
        if list.apply(op) {
            self.save_manual_tests(&list)?;
        }
        Ok(list)
    }

    /// Loads recent results, newest last.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the file exists but cannot be read.
    pub fn load_results(&self) -> Result<Vec<IssueResult>, StoreError> {
        Ok(read_json(&self.dir.join(RESULTS_FILE))?.unwrap_or_default())
    }

    /// Loads archived results, oldest first (empty when nothing was archived yet).
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the file exists but cannot be read.
    pub fn load_archive(&self) -> Result<Vec<IssueResult>, StoreError> {
        Ok(read_json(&self.dir.join(ARCHIVE_FILE))?.unwrap_or_default())
    }

    /// Archives or restores results and saves both lists. Returns the results and the archive.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when reading or writing fails.
    pub fn update_archive(
        &self,
        op: &ArchiveOp,
    ) -> Result<(Vec<IssueResult>, Vec<IssueResult>), StoreError> {
        let _guard = RESULTS_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut results = self.load_results()?;
        let mut archive = self.load_archive()?;
        if apply_archive_op(op, &mut results, &mut archive, MAX_RESULTS) {
            // Save the list that gained the entry first: a crash in between duplicates a
            // result instead of losing it.
            let results_path = self.dir.join(RESULTS_FILE);
            let archive_path = self.dir.join(ARCHIVE_FILE);
            if matches!(op, ArchiveOp::Archive(_)) {
                write_json(&archive_path, &archive)?;
                write_json(&results_path, &results)?;
            } else {
                write_json(&results_path, &results)?;
                write_json(&archive_path, &archive)?;
            }
        }
        Ok((results, archive))
    }

    /// Appends a result, keeping the newest 50.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when reading or writing fails.
    pub fn append_result(&self, result: IssueResult) -> Result<Vec<IssueResult>, StoreError> {
        let _guard = RESULTS_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut results = self.load_results()?;
        results.push(result);
        let excess = results.len().saturating_sub(MAX_RESULTS);
        results.drain(..excess);
        write_json(&self.dir.join(RESULTS_FILE), &results)?;
        Ok(results)
    }

    /// Last merge method used in the PR view for this repository.
    pub fn merge_method(&self) -> Option<MergeMethod> {
        read_json::<GithubPrefs>(&self.dir.join("github.json"))
            .inspect_err(|err| tracing::warn!(%err, "Could not read the last merge method"))
            .ok()
            .flatten()
            .and_then(|prefs| prefs.merge_method)
    }

    /// Remembers the merge method.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when writing fails.
    pub fn save_merge_method(&self, method: MergeMethod) -> Result<(), StoreError> {
        write_json(
            &self.dir.join("github.json"),
            &GithubPrefs {
                merge_method: Some(method),
            },
        )
    }
}

pub(crate) fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, StoreError> {
    match creso_core::sharing::retry_transient(|| fs::read(path)) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

pub(crate) fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), StoreError> {
    write_atomic(path, &serde_json::to_vec_pretty(value)?)
}

/// Atomically writes `bytes` to `path` via a unique temp file in the same directory, synced to
/// disk before renaming.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .ok_or_else(|| io::Error::other("invalid Pilot storage path"))?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    creso_core::sharing::persist(temp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests;
