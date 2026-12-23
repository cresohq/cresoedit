//! Runs that continue on the next Play: stopped runs and retried failures.
//!
//! Stop keeps a run whose agent already worked (also one waiting for a usage limit to reset):
//! its worktree, branch, and chat stay, and the next Play continues them. The resume points are
//! saved in `resume.json`, so they survive a restart of CresoEdit.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::store::{PilotStore, StoreError, read_json, write_json};

const RESUME_FILE: &str = "resume.json";

/// Why a stopped run continues on the next Play (told to the agent).
pub const STOPPED_REASON: &str = "The run was stopped by the user.";

/// Why a run that CresoEdit left behind when it ended continues (told to the agent).
pub const LEFT_BEHIND_REASON: &str = "CresoEdit ended while the run was in progress.";

/// Why a run continues on work an earlier run left behind (told to the agent).
pub const RETAINED_REASON: &str =
    "An earlier run left work in the worktree or on the issue branch, which was kept.";

/// Where an issue continues when the Pilot takes it next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResumePoint {
    /// Chat of the earlier run, continued when it can be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    /// Why the earlier run ended (told to the agent).
    #[serde(default)]
    pub reason: String,
}

/// What is known about a run that ends before it is done.
#[derive(Debug, Clone, Copy)]
pub struct StoppedRun<'a> {
    /// Why the run ends ([`STOPPED_REASON`], [`LEFT_BEHIND_REASON`]).
    pub reason: &'a str,
    /// Chat the agent works in now.
    pub chat_id: Option<&'a str>,
    /// Per provider: its chat that a usage limit interrupted in this run.
    pub limited_chats: &'a [Option<String>],
    /// An earlier chat of the run ended before it was finished.
    pub interrupted: bool,
    /// The run continues an earlier one (retry or stopped run).
    pub resume: Option<&'a ResumePoint>,
}

/// Where a stopped run continues on the next Play, or `None` when no agent worked in it yet
/// (then its worktree holds nothing and is removed).
///
/// The chat working now is continued first, then a chat a usage limit interrupted, then the
/// chat of the run it continued itself.
pub fn stop_resume_point(run: &StoppedRun<'_>) -> Option<ResumePoint> {
    let limited = run
        .limited_chats
        .iter()
        .flatten()
        .next()
        .map(String::as_str);
    let chat_id = run.chat_id.or(limited);
    if let Some(resume) = run.resume {
        return Some(ResumePoint {
            chat_id: chat_id
                .map(ToOwned::to_owned)
                .or_else(|| resume.chat_id.clone()),
            reason: resume.reason.clone(),
        });
    }
    (chat_id.is_some() || run.interrupted).then(|| ResumePoint {
        chat_id: chat_id.map(ToOwned::to_owned),
        reason: run.reason.to_owned(),
    })
}

/// Whether a leftover worktree holds work: uncommitted changes or commits not on the base.
pub const fn holds_work(uncommitted: bool, commits_ahead: u64) -> bool {
    uncommitted || commits_ahead > 0
}

impl PilotStore {
    /// Loads the saved resume points by issue (empty when none were saved).
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the file exists but cannot be read.
    pub fn load_resume_points(&self) -> Result<BTreeMap<u64, ResumePoint>, StoreError> {
        Ok(read_json(&self.dir().join(RESUME_FILE))?.unwrap_or_default())
    }

    /// Saves the resume points (replaces the file).
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when writing fails.
    pub fn save_resume_points(
        &self,
        points: &BTreeMap<u64, ResumePoint>,
    ) -> Result<(), StoreError> {
        write_json(&self.dir().join(RESUME_FILE), points)
    }
}

#[cfg(test)]
mod tests;
