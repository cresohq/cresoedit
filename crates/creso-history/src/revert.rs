//! Undoing one agent turn while keeping changes made by other agents and by the user.
//!
//! Each run of consecutive versions written by the turn is reversed with a three-way merge
//! (`base` = after the run, `ours` = current file, `theirs` = before the run), latest run first.
//! Edits made by anyone else in between survive. Files where the turn's edits overlap other
//! edits are left untouched and reported.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use crate::attribution;
use crate::error::HistoryError;
use crate::fsutil::{DiskText, check_protected, checked_path, read_text, write_content};
use crate::merge::merge3;
use crate::model::{Owner, TurnInfo, TurnRef, Version, VersionSource};
use crate::store::HistoryStore;

/// Serializes restores so two undo operations never interleave writes.
static REVERT_WRITES: Mutex<()> = Mutex::new(());

/// A file that is left as it is, with the reason shown to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevertConflict {
    /// Project-relative path.
    pub path: PathBuf,
    /// Why the file cannot safely be restored.
    pub reason: String,
}

#[derive(Debug, Clone)]
struct PlannedFile {
    key: String,
    current: DiskText,
    restored: Option<String>,
}

/// Preview of undoing one agent turn, checked file by file.
#[derive(Debug, Clone)]
pub struct RevertPlan {
    files: Vec<PlannedFile>,
    conflicts: Vec<RevertConflict>,
    shared_changes: usize,
}

/// Result of applying a [`RevertPlan`].
#[derive(Debug, Default)]
pub struct RevertOutcome {
    /// Absolute paths of restored files.
    pub restored: Vec<PathBuf>,
    /// Files that changed between preview and apply and were therefore left alone.
    pub late_conflicts: Vec<RevertConflict>,
}

impl RevertPlan {
    /// Number of files that will be restored.
    pub const fn file_count(&self) -> usize {
        self.files.len()
    }

    /// Project-relative paths of the files that will be restored.
    pub fn file_paths(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.files.iter().map(|file| PathBuf::from(&file.key))
    }

    /// Files that will be left as they are.
    pub fn conflicts(&self) -> &[RevertConflict] {
        &self.conflicts
    }

    /// Changes made while another agent edited the same file, which are kept.
    pub const fn shared_changes(&self) -> usize {
        self.shared_changes
    }
}

impl HistoryStore {
    /// Previews undoing every recorded file change of `turn`.
    ///
    /// # Errors
    ///
    /// Returns an error when the history cannot be loaded.
    pub fn plan_turn_revert(
        &self,
        turn: &TurnRef,
        protected: &BTreeSet<PathBuf>,
    ) -> Result<RevertPlan, HistoryError> {
        let missed;
        let snapshot: Vec<(String, Vec<Version>, BTreeMap<TurnRef, TurnInfo>)> = {
            let state = self.lock()?;
            let info = state.turns.get(turn);
            missed = info.map_or_else(BTreeSet::new, |info| info.missed.clone());
            let keys = state
                .turns
                .get(turn)
                .map_or_else(Vec::new, |info| info.paths.keys().cloned().collect());
            keys.into_iter()
                .map(|key| {
                    let versions = state.files.get(&key).cloned().unwrap_or_default();
                    let turns = state
                        .turns
                        .iter()
                        .filter(|(_, info)| info.paths.contains_key(&key))
                        .map(|(turn, info)| (turn.clone(), info.clone()))
                        .collect();
                    (key, versions, turns)
                })
                .collect()
        };
        let mut plan = RevertPlan {
            files: Vec::new(),
            conflicts: Vec::new(),
            shared_changes: 0,
        };
        for (key, versions, turns) in snapshot {
            let owners: Vec<Owner> = versions
                .iter()
                .map(|version| attribution::owner(&key, version, &turns))
                .collect();
            plan.shared_changes += owners
                .iter()
                .filter(|owner| matches!(owner, Owner::Shared(all) if all.contains(turn)))
                .count();
            if missed.contains(&key) {
                plan.conflicts.push(RevertConflict {
                    path: PathBuf::from(&key),
                    reason: String::from(
                        "The agent changed it while CresoEdit was closing or starting, so not every change was recorded",
                    ),
                });
                continue;
            }
            match self.plan_file(&key, &versions, &owners, turn, protected) {
                Ok(Some(file)) => plan.files.push(file),
                Ok(None) => {}
                Err(reason) => plan.conflicts.push(RevertConflict {
                    path: PathBuf::from(&key),
                    reason,
                }),
            }
        }
        Ok(plan)
    }

    fn plan_file(
        &self,
        key: &str,
        versions: &[Version],
        owners: &[Owner],
        turn: &TurnRef,
        protected: &BTreeSet<PathBuf>,
    ) -> Result<Option<PlannedFile>, String> {
        let runs = owned_runs(owners, turn);
        if runs.is_empty() {
            return Ok(None);
        }
        let full = checked_path(&self.root, key).map_err(|err| err.to_string())?;
        check_protected(&full, protected).map_err(|err| err.to_string())?;
        let current = read_text(&full, self.max_file_bytes());
        let mut restored = match &current {
            DiskText::Missing => None,
            DiskText::Text(text) => Some(text.clone()),
            DiskText::Untrackable => {
                return Err(String::from(
                    "Local history only records UTF-8 text files; this file is binary, too large, or in another encoding",
                ));
            }
        };
        for (first, last) in runs.into_iter().rev() {
            let before_index = first
                .checked_sub(1)
                .filter(|_| {
                    versions
                        .get(first..=last)
                        .is_some_and(|run| run.iter().all(|v| v.continuous))
                })
                .ok_or_else(|| String::from("No earlier version was recorded"))?;
            let before = version_text(self, versions.get(before_index))?;
            let after = version_text(self, versions.get(last))?;
            restored = revert_step(restored, before.as_deref(), after.as_deref())?;
        }
        if current.matches(restored.as_deref()) {
            return Ok(None);
        }
        Ok(Some(PlannedFile {
            key: key.to_owned(),
            current,
            restored,
        }))
    }

    /// Applies a confirmed plan, rechecking every file immediately before writing it.
    pub fn apply_revert(&self, plan: RevertPlan, protected: &BTreeSet<PathBuf>) -> RevertOutcome {
        let _guard = REVERT_WRITES.lock().unwrap_or_else(PoisonError::into_inner);
        let mut outcome = RevertOutcome::default();
        for file in plan.files {
            match self.apply_file(&file, protected) {
                Ok(path) => outcome.restored.push(path),
                Err(reason) => outcome.late_conflicts.push(RevertConflict {
                    path: PathBuf::from(&file.key),
                    reason,
                }),
            }
        }
        outcome
    }

    fn apply_file(
        &self,
        file: &PlannedFile,
        protected: &BTreeSet<PathBuf>,
    ) -> Result<PathBuf, String> {
        let full = checked_path(&self.root, &file.key).map_err(|err| err.to_string())?;
        check_protected(&full, protected).map_err(|err| err.to_string())?;
        if read_text(&full, self.max_file_bytes()) != file.current {
            return Err(String::from("File changed after the preview"));
        }
        write_content(&full, file.restored.as_deref()).map_err(|err| err.to_string())?;
        let after = file
            .restored
            .clone()
            .map_or(DiskText::Missing, DiskText::Text);
        if let Err(err) =
            self.note_own_write(&file.key, &file.current, &after, VersionSource::Revert)
        {
            tracing::warn!(
                ?err,
                "Could not record an undone agent edit in local history"
            );
        }
        Ok(self.absolute(&file.key))
    }
}

fn version_text(store: &HistoryStore, version: Option<&Version>) -> Result<Option<String>, String> {
    let version = version.ok_or_else(|| String::from("No earlier version was recorded"))?;
    store
        .text_of(version)
        .map_err(|err| format!("An earlier version cannot be read: {err}"))
}

/// Maximal runs `(first, last)` of consecutive versions owned by `turn`.
fn owned_runs(owners: &[Owner], turn: &TurnRef) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (index, owner) in owners.iter().enumerate() {
        if !matches!(owner, Owner::Turn(t) if t == turn) {
            continue;
        }
        match runs.last_mut() {
            Some((_, last)) if *last + 1 == index => *last = index,
            _ => runs.push((index, index)),
        }
    }
    runs
}

/// Reverses one run (`before` → `after`) on the current content.
pub(crate) fn revert_step(
    current: Option<String>,
    before: Option<&str>,
    after: Option<&str>,
) -> Result<Option<String>, String> {
    if before == after {
        return Ok(current);
    }
    match (before, after, current) {
        (None, Some(after), Some(current)) if current == after => Ok(None),
        (None, Some(_), Some(_)) => Err(String::from("Changed after the agent created it")),
        (None, _, None) => Ok(None),
        (None, None, Some(current)) => Ok(Some(current)),
        (Some(before), None, None) => Ok(Some(before.to_owned())),
        (Some(before), None, Some(current)) if current == before => Ok(Some(current)),
        (Some(_), None, Some(_)) => Err(String::from("Recreated after the agent deleted it")),
        (Some(before), Some(after), Some(current)) => merge3(after, &current, before)
            .map(Some)
            .map_err(|_| String::from("Someone else changed the same lines afterwards")),
        (Some(_), Some(_), None) => Err(String::from("Deleted after the agent edited it")),
    }
}

#[cfg(test)]
mod tests {
    use super::{owned_runs, revert_step};
    use crate::model::{Owner, TurnRef};

    #[test]
    fn groups_consecutive_versions_of_the_turn() {
        let turn = TurnRef {
            chat_id: "a".into(),
            prompt_id: 1,
        };
        let other = Owner::Turn(TurnRef {
            chat_id: "b".into(),
            prompt_id: 1,
        });
        let mine = Owner::Turn(turn.clone());
        let owners = [Owner::Unknown, mine.clone(), mine.clone(), other, mine];
        assert_eq!(owned_runs(&owners, &turn), [(1, 2), (4, 4)]);
    }

    #[test]
    fn reverses_creations_deletions_and_edits() {
        let text = |s: &str| Some(s.to_owned());
        assert_eq!(revert_step(text("new"), None, Some("new")), Ok(None));
        assert!(revert_step(text("edited"), None, Some("new")).is_err());
        assert_eq!(revert_step(None, Some("old"), None), Ok(text("old")));
        assert!(revert_step(text("again"), Some("old"), None).is_err());
        assert_eq!(
            revert_step(
                text("a\nB\nc\nD\n"),
                Some("a\nb\nc\nd\n"),
                Some("a\nB\nc\nd\n")
            ),
            Ok(text("a\nb\nc\nD\n"))
        );
        assert!(revert_step(None, Some("a"), Some("b")).is_err());
        assert_eq!(
            revert_step(text("x"), Some("same"), Some("same")),
            Ok(text("x"))
        );
    }
}
