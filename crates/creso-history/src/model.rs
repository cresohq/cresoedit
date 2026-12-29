//! Public value types describing file versions, agent turns, and who changed what.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// One agent turn: the chat and the user prompt that started it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TurnRef {
    /// Stable local chat identifier.
    pub chat_id: String,
    /// Message ID of the user prompt that started the turn.
    pub prompt_id: u64,
}

/// Why a version was recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionSource {
    /// Content known before the first recorded change (from Git or a first read).
    Baseline,
    /// A change observed on disk (editor save, agent, tool, or another program).
    Disk,
    /// CresoEdit undid an agent turn.
    Revert,
    /// CresoEdit restored an earlier version.
    Restore,
}

/// Who most likely made a change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Owner {
    /// Exactly one agent turn claimed this file while the change happened.
    Turn(TurnRef),
    /// Several agents claimed this file at the same time, so the change is shared.
    Shared(Vec<TurnRef>),
    /// No agent claimed the file (editor save, shell command, or another program).
    Unknown,
}

/// One row in a file's local history, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineEntry {
    /// Version identifier for reading or restoring this content.
    pub version_id: u64,
    /// When the change was observed.
    pub at: SystemTime,
    /// Why this version exists.
    pub source: VersionSource,
    /// Agent turn that made the change, if attributable.
    pub owner: Owner,
    /// Display label of the owning agent turn (provider and chat title).
    pub owner_label: Option<String>,
    /// `false` when this version records the deletion of the file.
    pub exists: bool,
    /// Lines added compared with the previous version (0 when unknown).
    pub lines_added: usize,
    /// Lines removed compared with the previous version (0 when unknown).
    pub lines_removed: usize,
    /// The content of this version or the one before could not be read, so the line counts are
    /// missing.
    pub unreadable: bool,
}

/// Stored file version (content is addressed by `blob`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Version {
    pub(crate) id: u64,
    pub(crate) at_ms: u64,
    /// Content hash, or `None` when the file did not exist.
    pub(crate) blob: Option<String>,
    pub(crate) source: VersionSource,
    /// The previous version of this file was on disk right before this change.
    pub(crate) continuous: bool,
}

/// First and last time a turn announced an edit to one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClaimSpan {
    pub(crate) first_ms: u64,
    pub(crate) last_ms: u64,
}

/// Recorded activity window and claimed files of one agent turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TurnInfo {
    pub(crate) label: String,
    pub(crate) started_ms: u64,
    pub(crate) ended_ms: Option<u64>,
    pub(crate) paths: BTreeMap<String, ClaimSpan>,
    /// Files it changed while nothing was recorded.
    pub(crate) missed: BTreeSet<String>,
}

pub(crate) fn to_ms(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |dur| u64::try_from(dur.as_millis()).unwrap_or(u64::MAX))
}

pub(crate) fn from_ms(ms: u64) -> SystemTime {
    UNIX_EPOCH
        .checked_add(Duration::from_millis(ms))
        .unwrap_or(UNIX_EPOCH)
}
