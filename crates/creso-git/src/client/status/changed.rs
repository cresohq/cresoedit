//! The status after a few known files changed, without looking at the whole project again.
//!
//! `git status` compares every tracked file with the index and walks every folder for new files.
//! In a large project that takes most of a second of CPU time, after every save. As long as the
//! index and the commit stay the same, only the entries of the changed files can differ from the
//! last status, so only these are asked for.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::super::refs::{GitDirs, Stamp};
use super::super::{GitRepo, literal_pathspec};
use crate::types::{FileChangeKind, StatusEntry};
use crate::{GitError, RepoSummary};

/// With more changed files than this, looking at the whole project is about as fast.
const MAX_CHANGED: usize = 50;

/// How long changed files are added to the same full status, so changes nobody reports (in
/// folders the file watcher skips, or in the user's global ignore file) are not missed for long.
const MAX_AGE: Duration = Duration::from_secs(30);

/// Without any reported change, the last full status counts for this many times as long as it
/// took. A regular check of a large project then rarely compares everything, and a small project
/// is compared every time.
const AGE_PER_DURATION: u32 = 100;

/// Asks about no file at all: Git still tells the branch and the commit.
const NO_FILES: &str = ":(literal).git";

/// Whether file names usually match in upper and lower case. The index can then name a file
/// differently than the folder it is in.
const IGNORES_CASE: bool = cfg!(any(target_os = "macos", target_os = "windows"));

/// Files that decide how other files show up in the status.
const RULE_FILES: [&str; 3] = [".gitignore", ".gitattributes", ".gitmodules"];

/// The last status read through a [`GitRepo`], shared by its clones.
#[derive(Debug, Clone, Default)]
pub(in crate::client) struct StatusCache(Arc<Mutex<CacheState>>);

#[derive(Debug, Default)]
struct CacheState {
    /// Counts every write, so a slow reader notices that another one was faster.
    revision: u64,
    snapshot: Option<Arc<Snapshot>>,
}

#[derive(Debug)]
struct Snapshot {
    metadata: Metadata,
    /// The checked out commit as `git status` names it.
    head: String,
    summary: RepoSummary,
    /// When the last status of the whole project started.
    full_at: Instant,
    /// How long that status took.
    full_took: Duration,
}

impl Snapshot {
    /// Whether it is recent enough to only add changed files, or to use it again without any.
    fn is_recent(&self, has_changes: bool) -> bool {
        let max_age = if has_changes {
            MAX_AGE
        } else {
            MAX_AGE.min(self.full_took.saturating_mul(AGE_PER_DURATION))
        };
        self.full_at.elapsed() < max_age
    }
}

/// A status that is being read, with what the repository looked like before.
#[derive(Debug)]
pub(super) struct Reading {
    revision: u64,
    metadata: Option<Metadata>,
    full_at: Instant,
}

impl StatusCache {
    /// Call this before a status of the whole project at `root` is read.
    pub(super) fn begin(&self, root: &Path) -> Reading {
        let revision = self.lock().revision;
        Reading {
            revision,
            // Taken before reading: a change meanwhile is noticed by the next status.
            metadata: Metadata::take(root),
            full_at: Instant::now(),
        }
    }

    /// Remembers what was read.
    pub(super) fn finish(&self, reading: Reading, stdout: &[u8], summary: &RepoSummary) {
        let snapshot = reading
            .metadata
            .zip(head(stdout))
            .map(|(metadata, head)| Snapshot {
                metadata,
                head,
                summary: summary.clone(),
                full_at: reading.full_at,
                full_took: reading.full_at.elapsed(),
            });
        self.store(reading.revision, snapshot);
    }

    /// Makes the next status look at the whole project.
    pub(super) fn forget(&self) {
        let revision = self.lock().revision;
        self.store(revision, None);
    }

    fn last(&self) -> (u64, Option<Arc<Snapshot>>) {
        let state = self.lock();
        (state.revision, state.snapshot.clone())
    }

    /// Keeps `snapshot` unless something was stored since `revision`: then it is unknown which
    /// of the two saw a file last, and neither is kept.
    fn store(&self, revision: u64, snapshot: Option<Snapshot>) {
        let mut state = self.lock();
        state.snapshot = snapshot
            .filter(|_| state.revision == revision)
            .map(Arc::new);
        state.revision = state.revision.wrapping_add(1);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, CacheState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl GitRepo {
    /// The status after the files or folders at the absolute paths `changed` were written,
    /// created, removed, or renamed since the last status read through this handle or a clone.
    ///
    /// `changed` names every change below the folder `watched`. Gives the same as
    /// [`Self::status`]: it looks only at these paths when `watched` covers the repository, the
    /// last status is recent, and the changes cannot affect other files, and at the whole project
    /// otherwise. Without any change it only checks for a changed index, commit, or rule.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git status` fails.
    pub fn status_after_changes(
        &self,
        watched: &Path,
        changed: &BTreeSet<PathBuf>,
    ) -> Result<RepoSummary, GitError> {
        let watched = watched.canonicalize();
        let covers_all = watched.is_ok_and(|watched| self.root.starts_with(watched));
        let summary = covers_all.then(|| self.changed_status(changed)).flatten();
        summary.map_or_else(|| self.status(), Ok)
    }

    /// The last status with new entries for `changed`; `None` when that is not known to be right.
    fn changed_status(&self, changed: &BTreeSet<PathBuf>) -> Option<RepoSummary> {
        let (revision, last) = self.status_cache.last();
        let last = last.filter(|last| last.is_recent(!changed.is_empty()))?;
        // The commit a submodule is at can change without a reported file.
        let has_submodules = self.root.join(".gitmodules").exists();
        if has_submodules || changed.len() > MAX_CHANGED {
            return None;
        }
        let metadata = Metadata::take(&self.root).filter(|now| *now == last.metadata)?;
        let paths = ChangedFiles::of(&self.root, changed)?;
        if has_worktree_rename(&last.summary) || paths.are_inside_entry(&last.summary) {
            return None;
        }

        let pathspecs = paths.pathspecs();
        // Without optional locks Git leaves the index alone, which keeps the last status valid.
        let mut args = vec!["--no-optional-locks", "status", "--porcelain=v2"];
        args.extend(["--branch", "-z", "-uall", "--"]);
        args.extend(pathspecs.iter().map(String::as_str));
        let stdout = self.run_git(&args).ok()?;
        let current = self.parse_status(&stdout);
        let head = head(&stdout).filter(|head| *head == last.head)?;
        // The index may have changed while Git was reading it.
        if has_worktree_rename(&current) || Metadata::take(&self.root)? != metadata {
            return None;
        }

        let summary = paths.merge(&last.summary, current);
        self.status_cache.store(
            revision,
            Some(Snapshot {
                metadata,
                head,
                summary: summary.clone(),
                full_at: last.full_at,
                full_took: last.full_took,
            }),
        );
        Some(summary)
    }
}

/// The commit a `git status --porcelain=v2 --branch -z` output belongs to.
fn head(stdout: &[u8]) -> Option<String> {
    stdout
        .split(|byte| *byte == 0)
        .find_map(|record| record.strip_prefix(b"# branch.oid "))
        .map(|oid| String::from_utf8_lossy(oid).into_owned())
}

/// Whether a file of the index is compared as renamed or copied in the working tree. This needs
/// `git add --intent-to-add` and pairs files with each other, so they cannot be read one by one.
fn has_worktree_rename(summary: &RepoSummary) -> bool {
    summary.unstaged.iter().any(|entry| {
        entry.kind == FileChangeKind::Added
            || (entry.original_path.is_some()
                && !summary.staged.iter().any(|staged| {
                    staged.path == entry.path && staged.original_path == entry.original_path
                }))
    })
}

/// Size, time, and identity of the files under `.git` that decide what the status says about
/// files that did not change.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Metadata([Option<Stamp>; 6]);

impl Metadata {
    /// `None` when the repository has to be asked through Git, see [`GitDirs::of`].
    fn take(root: &Path) -> Option<Self> {
        if std::env::var_os("GIT_INDEX_FILE").is_some() {
            return None;
        }
        let dirs = GitDirs::of(root)?;
        Some(Self([
            Stamp::read(&dirs.own.join("index")),
            Stamp::read(&dirs.own.join("config.worktree")),
            Stamp::read(&dirs.own.join("info/sparse-checkout")),
            Stamp::read(&dirs.common.join("config")),
            Stamp::read(&dirs.common.join("info/exclude")),
            Stamp::read(&dirs.common.join("info/attributes")),
        ]))
    }
}

/// Changed files and folders as Git names them, relative to the repository, in the form that
/// [`comparable`] gives.
#[derive(Debug)]
struct ChangedFiles(BTreeSet<String>);

impl ChangedFiles {
    /// `None` when a path is outside the repository, belongs to a nested one, or can change the
    /// entries of other files.
    fn of(root: &Path, changed: &BTreeSet<PathBuf>) -> Option<Self> {
        let mut relative = BTreeSet::new();
        for path in changed {
            for real in real_paths(path)? {
                relative.insert(git_name(real.strip_prefix(root).ok()?)?);
            }
        }
        let mut checked = HashSet::new();
        for path in &relative {
            let folders = Path::new(path).ancestors();
            for folder in folders.filter(|folder| !folder.as_os_str().is_empty()) {
                if checked.insert(folder)
                    && root.join(folder).join(".git").symlink_metadata().is_ok()
                {
                    return None;
                }
            }
        }
        let names = relative.iter().map(|path| comparable(path).into_owned());
        Some(Self(names.collect()))
    }

    fn pathspecs(&self) -> Vec<String> {
        let paths = self.0.iter();
        if self.0.is_empty() {
            vec![NO_FILES.to_owned()]
        } else if IGNORES_CASE {
            paths
                .map(|path| format!(":(icase,literal){path}"))
                .collect()
        } else {
            paths.map(|path| literal_pathspec(path)).collect()
        }
    }

    /// Whether `path` is one of the changed files or lies in a changed folder.
    fn contain(&self, path: &str) -> bool {
        let path = comparable(path);
        self.0.contains(path.as_ref())
            || path.match_indices('/').any(|(end, _)| {
                path.get(..end)
                    .is_some_and(|folder| self.0.contains(folder))
            })
    }

    /// Whether a changed path lies below something `summary` lists as one entry: a submodule or
    /// another repository.
    fn are_inside_entry(&self, summary: &RepoSummary) -> bool {
        let lists = [&summary.staged, &summary.unstaged, &summary.untracked];
        lists.into_iter().flatten().any(|entry| {
            let folder = comparable(entry.path.trim_end_matches('/'));
            (entry.is_submodule || folder.len() < entry.path.len())
                && self
                    .0
                    .iter()
                    .any(|path| Path::new(path).starts_with(folder.as_ref()))
        })
    }

    /// Replaces the entries of the changed files in `last` with those in `current`.
    fn merge(&self, last: &RepoSummary, current: RepoSummary) -> RepoSummary {
        let replace = |last: &[StatusEntry], current: Vec<StatusEntry>| {
            let unchanged = last.iter().filter(|entry| !self.contain(&entry.path));
            let mut entries: Vec<StatusEntry> = unchanged.cloned().chain(current).collect();
            // The order of `git status`.
            entries.sort_by(|a, b| a.path.cmp(&b.path));
            entries
        };
        let mut unstaged = current.unstaged;
        for entry in &mut unstaged {
            // Asked for one side of a staged rename, Git does not see the rename.
            let staged = last.staged.iter().find(|staged| staged.path == entry.path);
            entry.original_path = staged.and_then(|staged| staged.original_path.clone());
        }
        RepoSummary {
            unstaged: replace(&last.unstaged, unstaged),
            untracked: replace(&last.untracked, current.untracked),
            // Both only compare the index with the commit.
            staged: last.staged.clone(),
            conflicted: last.conflicted.clone(),
            ..current
        }
    }
}

/// A name of a file for comparing it with others: the index and the disk may write it
/// differently. Changed files only have ASCII letters where that matters, see [`git_name`].
fn comparable(path: &str) -> Cow<'_, str> {
    if IGNORES_CASE && path.bytes().any(|byte| byte.is_ascii_uppercase()) {
        path.to_ascii_lowercase().into()
    } else {
        path.into()
    }
}

/// Where a changed file really is, without links in its folders. A link that changed counts
/// itself and as its target. For a file in a folder that is gone, this is the removed folder.
fn real_paths(path: &Path) -> Option<Vec<PathBuf>> {
    let mut missing = path;
    let real = loop {
        let parent = missing.parent()?;
        if let Ok(real) = parent.canonicalize() {
            break real.join(missing.file_name()?);
        }
        missing = parent;
    };
    let target = path.canonicalize().ok().filter(|target| *target != real);
    Some(std::iter::once(real).chain(target).collect())
}

/// The name Git uses for a path inside the repository; `None` when a changed file there can
/// affect other files or when Git may spell its name differently.
fn git_name(relative: &Path) -> Option<String> {
    let mut name = String::new();
    for component in relative.components() {
        let Component::Normal(part) = component else {
            return None;
        };
        let part = part.to_str()?;
        if part.eq_ignore_ascii_case(".git") {
            return None;
        }
        if !name.is_empty() {
            name.push('/');
        }
        name.push_str(part);
    }
    let file = relative.file_name()?.to_str()?;
    let is_rule = RULE_FILES
        .iter()
        .any(|rule| file.eq_ignore_ascii_case(rule));
    // Git ignores the case only of ASCII letters, and macOS can encode the others differently.
    let is_ambiguous = IGNORES_CASE && !name.is_ascii();
    (!is_rule && !is_ambiguous).then_some(name)
}

#[cfg(test)]
mod tests;
