//! Optimistic, per-file rollback of edits attributed to a Codex turn.
mod patch;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, Permissions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};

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
#[derive(Debug, Clone, PartialEq, Eq)]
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

/// Result of a confirmed rollback. The conversation was rewound when this value is returned.
#[derive(Debug, Default)]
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

    /// Files excluded from the rollback.
    pub fn conflicts(&self) -> &[RewindConflict] {
        &self.conflicts
    }

    /// Whether commands or other tools ran without attributable edit records.
    pub const fn has_untracked_tools(&self) -> bool {
        self.untracked_tools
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
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing parent folder"))?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    // Same marker as `creso_core::atomic_write` so the Explorer never flashes the sibling.
    let mut temp = tempfile::Builder::new()
        .prefix(&format!(".{file_name}.creso-tmp-"))
        .tempfile_in(parent)?;
    temp.write_all(restored.as_bytes())?;
    if let Some(current) = &file.current {
        temp.as_file()
            .set_permissions(current.permissions.clone())?;
    }
    #[cfg(unix)]
    if file.current.is_none() {
        use std::os::unix::fs::PermissionsExt as _;
        temp.as_file()
            .set_permissions(Permissions::from_mode(0o644))?;
    }
    let path = check_current(root, file, protected)?;
    if file.current.is_some() {
        temp.persist(path)?;
    } else {
        temp.persist_noclobber(path)?;
    }
    Ok(())
}

fn conflict(path: PathBuf, error: &io::Error) -> RewindConflict {
    RewindConflict {
        path,
        reason: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "@@ -1,3 +1,3 @@\n header\n-before\n+after\n footer\n";

    fn change(path: &str, kind: ChangeKind, diff: &str) -> FileChange {
        FileChange {
            path: PathBuf::from(path),
            kind,
            diff: diff.to_owned(),
        }
    }

    fn turn(changes: Vec<FileChange>) -> CodexCheckpoint {
        CodexCheckpoint {
            thread_id: String::from("thread"),
            turn_id: String::from("turn"),
            changes,
            untracked_tools: false,
        }
    }

    #[test]
    fn rejects_missing_or_mixed_thread_boundaries() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let protected = BTreeSet::new();
        let first = turn(Vec::new());
        let other = CodexCheckpoint {
            thread_id: "other-thread".into(),
            ..turn(Vec::new())
        };
        assert!(RewindPlan::preview(root.path(), &[], &protected).is_err());
        assert!(RewindPlan::preview(root.path(), &[first, other], &protected).is_err());
        Ok(())
    }

    #[test]
    fn skips_files_that_become_dirty_before_apply() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().canonicalize()?.join("note.txt");
        fs::write(&path, "created\n")?;
        let checkpoint = CodexCheckpoint {
            untracked_tools: true,
            ..turn(vec![change("note.txt", ChangeKind::Create, "created\n")])
        };
        let plan = RewindPlan::preview(root.path(), &[checkpoint], &BTreeSet::new())?;
        assert!(plan.has_untracked_tools());
        assert_eq!(plan.file_count(), 1);
        let result = plan.apply(&BTreeSet::from([path.clone()]));
        assert_eq!(result.restored, Vec::<PathBuf>::new());
        assert_eq!(result.late_conflicts.len(), 1);
        assert_eq!(fs::read_to_string(path)?, "created\n");
        Ok(())
    }

    #[test]
    fn restores_other_files_and_preserves_parallel_changes() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let safe = root.path().join("safe.txt");
        let conflict = root.path().join("conflict.txt");
        let dirty = root.path().join("dirty.txt");
        let created = root.path().join("created.txt");
        fs::write(&safe, "header\nafter\nfooter\nother agent's new line\n")?;
        fs::write(&conflict, "header\nsomeone else's edit\nfooter\n")?;
        fs::write(&dirty, "header\nafter\nfooter\n")?;
        fs::write(&created, "new\n")?;

        let plan = RewindPlan::preview(
            root.path(),
            &[turn(vec![
                change("safe.txt", ChangeKind::Update, PATCH),
                change("conflict.txt", ChangeKind::Update, PATCH),
                change("dirty.txt", ChangeKind::Update, PATCH),
                change("created.txt", ChangeKind::Create, "new\n"),
                change("deleted.txt", ChangeKind::Delete, "deleted\n"),
            ])],
            &BTreeSet::from([dirty.clone()]),
        )?;
        assert_eq!(plan.file_count(), 3);
        assert_eq!(plan.conflicts().len(), 2);
        let result = plan.apply(&BTreeSet::new());
        assert_eq!(result.restored.len(), 3);
        assert_eq!(result.late_conflicts, [] as [RewindConflict; 0]);
        assert_eq!(
            fs::read_to_string(safe)?,
            "header\nbefore\nfooter\nother agent's new line\n"
        );
        assert_eq!(
            fs::read_to_string(conflict)?,
            "header\nsomeone else's edit\nfooter\n"
        );
        assert_eq!(fs::read_to_string(dirty)?, "header\nafter\nfooter\n");
        assert!(!created.exists());
        assert_eq!(
            fs::read_to_string(root.path().join("deleted.txt"))?,
            "deleted\n"
        );
        Ok(())
    }

    #[test]
    fn rejects_changes_after_preview_and_before_write() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let precheck = root.path().join("precheck.txt");
        let late = root.path().join("late.txt");
        for path in [&precheck, &late] {
            fs::write(path, "header\nafter\nfooter\n")?;
        }
        let mut plan = RewindPlan::preview(
            root.path(),
            &[turn(vec![
                change("precheck.txt", ChangeKind::Update, PATCH),
                change("late.txt", ChangeKind::Update, PATCH),
            ])],
            &BTreeSet::new(),
        )?;
        fs::write(&precheck, "later\n")?;
        plan.recheck(&BTreeSet::new());
        assert_eq!(plan.file_count(), 1);
        assert_eq!(plan.conflicts().len(), 1);
        fs::write(&late, "later still\n")?;
        let result = plan.apply(&BTreeSet::new());
        assert_eq!(result.restored, [] as [PathBuf; 0]);
        assert_eq!(result.late_conflicts.len(), 1);
        assert_eq!(fs::read_to_string(precheck)?, "later\n");
        assert_eq!(fs::read_to_string(late)?, "later still\n");
        Ok(())
    }

    #[test]
    fn reverses_later_turns_first_and_prefers_a_whole_file_conflict() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let linked = root.path().join("linked.txt");
        let final_patch = "@@ -1,3 +1,3 @@\n header\n-after\n+final\n footer\n";
        let turns = [
            turn(vec![change("linked.txt", ChangeKind::Update, PATCH)]),
            turn(vec![change("linked.txt", ChangeKind::Update, final_patch)]),
        ];
        fs::write(&linked, "header\nfinal\nfooter\n")?;
        assert_eq!(
            RewindPlan::preview(root.path(), &turns, &BTreeSet::new())?
                .apply(&BTreeSet::new())
                .restored
                .len(),
            1
        );
        assert_eq!(fs::read_to_string(&linked)?, "header\nbefore\nfooter\n");

        let conflicting = "@@ -1,3 +1,3 @@\n header\n-other-agent\n+final\n footer\n";
        let later = turn(vec![change("linked.txt", ChangeKind::Update, conflicting)]);
        fs::write(&linked, "header\nfinal\nfooter\n")?;
        let plan = RewindPlan::preview(
            root.path(),
            &[
                turn(vec![change("linked.txt", ChangeKind::Update, PATCH)]),
                later,
            ],
            &BTreeSet::new(),
        )?;
        assert_eq!(plan.conflicts().len(), 1);
        assert_eq!(plan.file_count(), 0);
        assert_eq!(fs::read_to_string(linked)?, "header\nfinal\nfooter\n");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rejects_entries_outside_the_project_and_symlinks() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let outside = tempfile::NamedTempFile::new()?;
        std::os::unix::fs::symlink(outside.path(), root.path().join("link.txt"))?;
        let plan = RewindPlan::preview(
            root.path(),
            &[turn(vec![
                change("../escape.txt", ChangeKind::Delete, "old\n"),
                change("link.txt", ChangeKind::Update, PATCH),
            ])],
            &BTreeSet::new(),
        )?;
        assert_eq!(plan.conflicts().len(), 2);
        assert_eq!(plan.file_count(), 0);
        Ok(())
    }
}
