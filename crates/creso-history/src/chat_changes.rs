//! Files the turns of one chat changed, for telling a new agent session what is already done.

use std::collections::BTreeSet;

use crate::attribution::{self, GRACE_MS};
use crate::error::HistoryError;
use crate::merge::line_stats;
use crate::model::{Owner, TurnInfo, TurnRef, Version, VersionSource};
use crate::store::HistoryStore;

/// One file changed while the turns of a chat ran.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatFileChange {
    /// Path relative to the project root.
    pub path: String,
    /// Lines added over all counted changes (0 when unknown).
    pub lines_added: usize,
    /// Lines removed over all counted changes (0 when unknown).
    pub lines_removed: usize,
    /// Turns that made the changes, sorted. Changes shared with other chats name their turns too.
    pub turns: Vec<TurnRef>,
    /// Some change happened while a turn of the chat ran but no agent claimed the file
    /// (shell command, editor save, or another program).
    pub unknown_source: bool,
}

/// What a picked change is compared with for its line counts.
enum Before {
    /// The first recorded version of the file: every line counts as added.
    Nothing,
    /// The version right before it was on disk when the change happened.
    Version(Version),
    /// The content before the change is unknown, so no lines are counted.
    Unknown,
}

/// A recorded change picked for the chat.
struct Change {
    before: Before,
    version: Version,
    owner: Owner,
}

/// The picked changes of one file and what happened to the file afterwards.
struct PickedFile {
    key: String,
    changes: Vec<Change>,
    /// The file's newest recorded version.
    latest: Version,
    /// A Local History undo or restore wrote the file after the chat's first change.
    undone: bool,
}

impl Before {
    /// Whether `latest` has exactly this content again.
    fn matches(&self, latest: &Version) -> bool {
        match self {
            Self::Nothing => latest.blob.is_none(),
            Self::Version(version) => version.blob == latest.blob,
            Self::Unknown => false,
        }
    }
}

/// Time window in which a turn of the chat could have changed files, widened by the grace period.
fn window(info: &TurnInfo) -> (u64, u64) {
    let last_claim = info.paths.values().map(|span| span.last_ms).max();
    let end = info
        .ended_ms
        .or(last_claim)
        .unwrap_or(info.started_ms)
        .max(info.started_ms);
    (
        info.started_ms.saturating_sub(GRACE_MS),
        end.saturating_add(GRACE_MS),
    )
}

/// Whether `owner` makes a change part of `chat_id`'s work. Changes owned only by other chats
/// are left out.
fn belongs_to_chat(owner: &Owner, chat_id: &str) -> bool {
    match owner {
        Owner::Turn(turn) => turn.chat_id == chat_id,
        Owner::Shared(turns) => turns.iter().any(|turn| turn.chat_id == chat_id),
        Owner::Unknown => true,
    }
}

impl HistoryStore {
    /// Files changed while the turns of `chat_id` ran, sorted by path.
    ///
    /// Reads only the chat's turns and the versions recorded inside their time windows (found by
    /// binary search per file); the content of matching versions is read for the line counts.
    ///
    /// # Errors
    ///
    /// Returns an error when the history cannot be loaded.
    pub fn chat_changes(&self, chat_id: &str) -> Result<Vec<ChatFileChange>, HistoryError> {
        let mut out = Vec::new();
        for file in self.pick_chat_versions(chat_id)? {
            let Some(first) = file.changes.first() else {
                continue;
            };
            // Undone or rewound since: nothing of the chat's work is left in this file.
            if first.before.matches(&file.latest) {
                continue;
            }
            let (lines_added, lines_removed) = if file.undone {
                // Part of the work was undone: count what is left compared with before the chat.
                self.version_line_stats(&first.before, &file.latest)
            } else {
                file.changes
                    .iter()
                    .fold((0_usize, 0_usize), |(added, removed), change| {
                        let (a, r) = self.version_line_stats(&change.before, &change.version);
                        (added.saturating_add(a), removed.saturating_add(r))
                    })
            };
            let mut turns = BTreeSet::new();
            let mut unknown_source = false;
            for change in file.changes {
                match change.owner {
                    Owner::Turn(turn) => {
                        turns.insert(turn);
                    }
                    Owner::Shared(shared) => turns.extend(shared),
                    Owner::Unknown => unknown_source = true,
                }
            }
            out.push(ChatFileChange {
                path: file.key,
                lines_added,
                lines_removed,
                turns: turns.into_iter().collect(),
                unknown_source,
            });
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    fn pick_chat_versions(&self, chat_id: &str) -> Result<Vec<PickedFile>, HistoryError> {
        let state = self.lock()?;
        let windows: Vec<(u64, u64)> = state
            .turns
            .iter()
            .filter(|(turn, _)| turn.chat_id == chat_id)
            .map(|(_, info)| window(info))
            .collect();
        if windows.is_empty() {
            return Ok(Vec::new());
        }
        let mut picked = Vec::new();
        for (key, versions) in &state.files {
            let mut indices = BTreeSet::new();
            for &(start, end) in &windows {
                let first = versions.partition_point(|version| version.at_ms < start);
                indices.extend(
                    versions
                        .iter()
                        .enumerate()
                        .skip(first)
                        .take_while(|(_, version)| version.at_ms <= end)
                        .filter(|(_, version)| version.source == VersionSource::Disk)
                        .map(|(index, _)| index),
                );
            }
            let mut changes = Vec::new();
            let mut first_index = None;
            for index in indices {
                let Some(version) = versions.get(index) else {
                    continue;
                };
                let owner = attribution::owner(key, version, &state.turns);
                if !belongs_to_chat(&owner, chat_id) {
                    continue;
                }
                first_index.get_or_insert(index);
                let before = match index.checked_sub(1).and_then(|i| versions.get(i)) {
                    None => Before::Nothing,
                    Some(previous) if version.continuous => Before::Version(previous.clone()),
                    Some(_) => Before::Unknown,
                };
                changes.push(Change {
                    before,
                    version: version.clone(),
                    owner,
                });
            }
            let (Some(first_index), Some(latest)) = (first_index, versions.last()) else {
                continue;
            };
            let undone = versions.iter().skip(first_index).any(|version| {
                matches!(
                    version.source,
                    VersionSource::Revert | VersionSource::Restore
                )
            });
            picked.push(PickedFile {
                key: key.clone(),
                changes,
                latest: latest.clone(),
                undone,
            });
        }
        Ok(picked)
    }

    /// Lines added and removed by `version` (0 when either side cannot be read).
    fn version_line_stats(&self, before: &Before, version: &Version) -> (usize, usize) {
        let old = match before {
            Before::Nothing => None,
            Before::Version(previous) => match self.text_of(previous) {
                Ok(old) => old,
                Err(_) => return (0, 0),
            },
            Before::Unknown => return (0, 0),
        };
        let Ok(new) = self.text_of(version) else {
            return (0, 0);
        };
        line_stats(old.as_deref().unwrap_or(""), new.as_deref().unwrap_or(""))
    }
}

#[cfg(test)]
mod tests;
