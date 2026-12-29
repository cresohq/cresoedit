//! Optimistic, per-file rollback of edits attributed to a Codex turn.
mod patch;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, Permissions};
use std::io::{self, BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use creso_core::{CoreError, ReadOnlyPolicy, atomic_create_with, atomic_write_with_policy};
use serde::{Deserialize, Serialize};

static REWIND_WRITES: Mutex<()> = Mutex::new(());

/// Completed Codex turn with the edit records needed to rewind it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexCheckpoint {
    pub(crate) thread_id: String,
    pub(crate) turn_id: String,
    pub(crate) changes: Vec<FileChange>,
    pub(crate) untracked_tools: bool,
}

impl CodexCheckpoint {
    /// Whether the checkpoint belongs to the currently connected thread.
    pub fn belongs_to(&self, thread_id: &str) -> bool {
        self.thread_id == thread_id
    }

    /// Iterates over the file paths modified during this Codex turn.
    pub fn changed_paths(&self) -> impl Iterator<Item = &Path> {
        self.changes.iter().map(|change| change.path.as_path())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FileChange {
    pub(crate) path: PathBuf,
    pub(crate) kind: ChangeKind,
    pub(crate) diff: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum ChangeKind {
    Update,
    Create,
    Delete,
    Unsupported,
}

/// File that must be left alone, with the reason shown to the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindConflict {
    /// Project-relative path, or the reported path when outside the project.
    pub path: PathBuf,
    /// Why the file cannot safely be restored.
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileState {
    text: String,
    permissions: Permissions,
}

#[derive(Debug, Clone)]
struct RewindFile {
    path: PathBuf,
    current: Option<FileState>,
    restored: Option<String>,
}

/// Preview built from all affected turns, with each file checked independently.
#[derive(Debug, Clone)]
pub struct RewindPlan {
    root: PathBuf,
    pub(crate) thread_id: String,
    pub(crate) before_turn_id: String,
    pub(crate) latest_turn_id: String,
    files: Vec<RewindFile>,
    conflicts: Vec<RewindConflict>,
    untracked_tools: bool,
}

/// What the user confirms before a rollback.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindPreview {
    /// Number of files that can be restored.
    pub files: usize,
    /// Files that stay as they are.
    pub conflicts: Vec<RewindConflict>,
    /// Whether tools ran that could have made additional, unrecorded file changes.
    pub has_untracked_tools: bool,
}

/// Result of a confirmed rollback. The conversation was rewound when this value is returned.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindResult {
    /// Absolute paths of the restored files.
    pub restored: Vec<PathBuf>,
    /// Files excluded in the confirmed preview.
    pub skipped: usize,
    /// Whether tools ran that could have made additional, unrecorded file changes.
    pub has_untracked_tools: bool,
    /// Additional file conflicts discovered after restoring the conversation.
    pub late_conflicts: Vec<RewindConflict>,
}

impl RewindPlan {
    /// A plan for the agent's side only: which turns go, without files.
    #[must_use]
    pub const fn of_turns(
        thread_id: String,
        before_turn_id: String,
        latest_turn_id: String,
    ) -> Self {
        Self {
            root: PathBuf::new(),
            thread_id,
            before_turn_id,
            latest_turn_id,
            files: Vec::new(),
            conflicts: Vec::new(),
            untracked_tools: false,
        }
    }

    /// The turns that go: the thread, the first of them, and the newest.
    #[must_use]
    pub fn turns(&self) -> (&str, &str, &str) {
        (&self.thread_id, &self.before_turn_id, &self.latest_turn_id)
    }

    /// Previews a chronological set of completed turns from the same thread.
    ///
    /// # Errors
    /// Returns an error if the project folder or the turn boundaries cannot be verified.
    pub fn preview(
        cwd: &Path,
        checkpoints: &[CodexCheckpoint],
        protected: &BTreeSet<PathBuf>,
    ) -> io::Result<Self> {
        let first = checkpoints
            .first()
            .ok_or_else(|| io::Error::other("No checkpoint"))?;
        let last = checkpoints.last().unwrap_or(first);
        if checkpoints
            .iter()
            .any(|turn| turn.thread_id != first.thread_id)
        {
            return Err(io::Error::other(
                "Checkpoints belong to different Codex threads",
            ));
        }
        let root = cwd.canonicalize()?;
        let mut changes_by_file = BTreeMap::<_, Vec<_>>::new();
        for change in checkpoints
            .iter()
            .rev()
            .flat_map(|turn| turn.changes.iter().rev())
        {
            let path = change
                .path
                .strip_prefix(cwd)
                .or_else(|_| change.path.strip_prefix(&root))
                .unwrap_or(&change.path);
            changes_by_file
                .entry(path.to_path_buf())
                .or_default()
                .push(change);
        }
        let mut plan = Self {
            root,
            thread_id: first.thread_id.clone(),
            before_turn_id: first.turn_id.clone(),
            latest_turn_id: last.turn_id.clone(),
            files: Vec::new(),
            conflicts: Vec::new(),
            untracked_tools: checkpoints.iter().any(|turn| turn.untracked_tools),
        };
        for (path, changes) in changes_by_file {
            match plan.preview_file(&path, &changes, protected) {
                Ok(Some(file)) => plan.files.push(file),
                Ok(None) => {}
                Err(err) => plan.conflicts.push(conflict(path, &err)),
            }
        }
        Ok(plan)
    }

    /// Number of files that passed the preview checks.
    pub const fn file_count(&self) -> usize {
        self.files.len()
    }

    /// What the user confirms.
    #[must_use]
    pub fn summary(&self) -> RewindPreview {
        RewindPreview {
            files: self.files.len(),
            conflicts: self.conflicts.clone(),
            has_untracked_tools: self.untracked_tools,
        }
    }

    /// Excludes files that changed after the preview or now have unsaved editor work.
    pub fn recheck(&mut self, protected: &BTreeSet<PathBuf>) {
        self.files
            .retain(|file| match check_current(&self.root, file, protected) {
                Ok(_) => true,
                Err(err) => {
                    self.conflicts.push(conflict(file.path.clone(), &err));
                    false
                }
            });
    }

    fn preview_file(
        &self,
        path: &Path,
        changes: &[&FileChange],
        protected: &BTreeSet<PathBuf>,
    ) -> io::Result<Option<RewindFile>> {
        let full_path = checked_path(&self.root, path)?;
        check_protected(&full_path, protected)?;
        let current = read_file(&full_path)?;
        let mut restored = current.as_ref().map(|file| file.text.clone());
        for change in changes {
            restored = match (change.kind, restored) {
                (ChangeKind::Update, Some(text)) => Some(patch::reverse(&text, &change.diff)?),
                (ChangeKind::Create, Some(text)) if text == change.diff => None,
                (ChangeKind::Delete, None) => Some(change.diff.clone()),
                (ChangeKind::Unsupported, _) => {
                    return Err(io::Error::other("Edit could not be attributed safely"));
                }
                _ => return Err(io::Error::other("File changed since the agent edit")),
            };
        }
        Ok(
            (current.as_ref().map(|file| &file.text) != restored.as_ref()).then(|| RewindFile {
                path: path.to_path_buf(),
                current,
                restored,
            }),
        )
    }

    /// Applies a confirmed preview after the conversation has been rewound.
    /// Rechecks every file immediately before modifying it.
    pub fn apply(self, protected: &BTreeSet<PathBuf>) -> RewindResult {
        let _write_guard = REWIND_WRITES.lock().unwrap_or_else(PoisonError::into_inner);
        let mut result = RewindResult {
            skipped: self.conflicts.len(),
            has_untracked_tools: self.untracked_tools,
            ..RewindResult::default()
        };
        for file in self.files {
            match apply_file(&self.root, &file, protected) {
                Ok(()) => result.restored.push(self.root.join(file.path)),
                Err(err) => result.late_conflicts.push(conflict(file.path, &err)),
            }
        }
        result
    }
}

fn checked_path(root: &Path, relative: &Path) -> io::Result<PathBuf> {
    let mut full_path = root.to_path_buf();
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(name) = part else {
            return Err(io::Error::other("Path is outside the project"));
        };
        if name.eq_ignore_ascii_case(".git") {
            return Err(io::Error::other("Path is inside Git metadata"));
        }
        full_path.push(name);
        let directory = parts.peek().is_some();
        match fs::symlink_metadata(&full_path) {
            Ok(meta) if (directory && meta.is_dir()) || (!directory && meta.is_file()) => {}
            Err(err) if !directory && err.kind() == io::ErrorKind::NotFound => {}
            _ => {
                return Err(io::Error::other(
                    "Path is missing or contains a link or special file",
                ));
            }
        }
    }
    if full_path == root {
        return Err(io::Error::other("Path is the project folder"));
    }
    Ok(full_path)
}

fn read_file(path: &Path) -> io::Result<Option<FileState>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(Some(FileState {
            text: fs::read_to_string(path)?,
            permissions: meta.permissions(),
        })),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
        _ => Err(io::Error::other("Expected a regular file")),
    }
}

fn check_protected(path: &Path, protected: &BTreeSet<PathBuf>) -> io::Result<()> {
    if protected.contains(path)
        || protected
            .iter()
            .any(|p| p.canonicalize().ok().as_deref() == Some(path))
    {
        return Err(io::Error::other("File has unsaved editor changes"));
    }
    Ok(())
}

fn check_current(
    root: &Path,
    file: &RewindFile,
    protected: &BTreeSet<PathBuf>,
) -> io::Result<PathBuf> {
    let path = checked_path(root, &file.path)?;
    check_protected(&path, protected)?;
    if read_file(&path)? != file.current {
        return Err(io::Error::other("File changed after the preview"));
    }
    Ok(path)
}

fn apply_file(root: &Path, file: &RewindFile, protected: &BTreeSet<PathBuf>) -> io::Result<()> {
    let path = checked_path(root, &file.path)?;
    let Some(restored) = &file.restored else {
        return fs::remove_file(check_current(root, file, protected)?);
    };
    // The editor's own save: a short temporary name (so a file whose name is near the 255-byte
    // limit can be rewound), the old file's permissions, extended attributes, owner, and other
    // hard links kept, and the directory synced. The file is rechecked right before it is put
    // in place; a deleted file is only recreated while nothing else is at its path.
    let write = |out: &mut BufWriter<File>| {
        out.write_all(restored.as_bytes())?;
        check_current(root, file, protected).map(drop)
    };
    let result = if file.current.is_some() {
        atomic_write_with_policy(&path, ReadOnlyPolicy::Overwrite, write)
    } else {
        atomic_create_with(&path, write)
    };
    result.map_err(CoreError::into_io_error)
}

fn conflict(path: PathBuf, error: &io::Error) -> RewindConflict {
    RewindConflict {
        path,
        reason: error.to_string(),
    }
}

#[cfg(test)]
mod tests;
