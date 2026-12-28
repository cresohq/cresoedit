//! Branches, history, and stashes of a repository, read again only when its refs changed.
//!
//! The Git panel refreshes after every save, and Autosave saves after every pause in typing.
//! A save changes none of these, so the metadata folder is checked for changes with a few
//! `stat` calls instead of starting three Git processes.

use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use super::GitRepo;
use crate::{BranchInfo, CommitNode, StashEntry};

/// How many commits [`GitRepo::refs_overview`] lists.
const HISTORY_LIMIT: usize = 80;

/// Everything the Git panel shows that only changes together with a ref.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefsOverview {
    /// Local and remote-tracking branches ([`GitRepo::branches`]).
    pub branches: Vec<BranchInfo>,
    /// The newest commits of all refs ([`GitRepo::log_graph`]).
    pub history: Vec<CommitNode>,
    /// The stash entries ([`GitRepo::stash_list`]).
    pub stashes: Vec<StashEntry>,
    /// Why some of the lists above could not be read and are empty.
    pub problem: Option<String>,
}

/// The last overview read through a [`GitRepo`] and the refs it belongs to, shared by its clones.
#[derive(Debug, Clone, Default)]
pub(super) struct RefsCache(Arc<Mutex<Option<(RefsFingerprint, RefsOverview)>>>);

impl RefsCache {
    fn get(&self, fingerprint: &RefsFingerprint) -> Option<RefsOverview> {
        let cached = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        cached
            .as_ref()
            .filter(|(known, _)| known == fingerprint)
            .map(|(_, overview)| overview.clone())
    }

    fn set(&self, entry: Option<(RefsFingerprint, RefsOverview)>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = entry;
    }
}

impl GitRepo {
    /// Lists the branches, the newest commits, and the stashes. A part that cannot be read is
    /// empty, and [`RefsOverview::problem`] names the reason.
    ///
    /// Answers from memory while no ref changed since the last call on this handle or a clone
    /// of it, no matter which program changed it.
    #[must_use]
    pub fn refs_overview(&self) -> RefsOverview {
        // Taken before reading: a ref that changes meanwhile is noticed by the next call.
        let fingerprint = GitDirs::of(&self.root).map(|dirs| RefsFingerprint::take(&dirs));
        if let Some(known) = fingerprint.as_ref().and_then(|now| self.refs.get(now)) {
            return known;
        }
        let branches = self.branches();
        let history = self.log_graph(HISTORY_LIMIT);
        let stashes = self.stash_list();
        let problem = [
            branches.as_ref().err(),
            history.as_ref().err(),
            stashes.as_ref().err(),
        ]
        .into_iter()
        .flatten()
        .next()
        .map(ToString::to_string);
        let overview = RefsOverview {
            branches: branches.unwrap_or_default(),
            history: history.unwrap_or_default(),
            stashes: stashes.unwrap_or_default(),
            problem,
        };
        self.refs.set(
            fingerprint
                .filter(|_| overview.problem.is_none())
                .map(|fingerprint| (fingerprint, overview.clone())),
        );
        overview
    }

    /// Makes the next [`Self::refs_overview`] ask Git again.
    pub fn forget_refs(&self) {
        self.refs.set(None);
    }
}

/// The metadata folders of a local working tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GitDirs {
    /// `HEAD` and the state of a merge or rebase; its own for every linked worktree.
    pub(super) own: PathBuf,
    /// Refs and config, shared by all worktrees.
    pub(super) common: PathBuf,
}

impl GitDirs {
    /// The folders of the working tree at `root`, found without starting Git.
    ///
    /// `None` for SSH projects, for layouts this does not know, and when the environment points
    /// Git somewhere else: ask Git then.
    pub(super) fn of(root: &Path) -> Option<Self> {
        const OVERRIDES: [&str; 2] = ["GIT_DIR", "GIT_COMMON_DIR"];
        if creso_ssh::is_remote(root) || OVERRIDES.iter().any(|var| std::env::var_os(var).is_some())
        {
            return None;
        }
        let dot_git = root.join(".git");
        if dot_git.is_dir() {
            return Some(Self {
                own: dot_git.clone(),
                common: dot_git,
            });
        }
        // A linked worktree or a submodule: `.git` is a file that names the folder.
        let link = fs::read_to_string(&dot_git).ok()?;
        let own = root.join(link.strip_prefix("gitdir:")?.trim());
        if !own.is_dir() {
            return None;
        }
        let common = fs::read_to_string(own.join("commondir"))
            .map_or_else(|_| own.clone(), |common| own.join(common.trim()));
        Some(Self { own, common })
    }
}

/// Size, time, and identity of every file that stores refs. Git replaces these files instead of
/// writing into them, so every change of a ref changes this value.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RefsFingerprint(Vec<(PathBuf, Option<Stamp>)>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
    inode: u64,
}

impl Stamp {
    /// The stamp of the file at `path`; `None` when there is none.
    pub(super) fn read(path: &Path) -> Option<Self> {
        fs::metadata(path).ok().as_ref().map(Self::of)
    }

    fn of(metadata: &Metadata) -> Self {
        Self {
            modified: metadata.modified().ok(),
            len: metadata.len(),
            #[cfg(unix)]
            inode: std::os::unix::fs::MetadataExt::ino(metadata),
            #[cfg(not(unix))]
            inode: 0,
        }
    }
}

impl RefsFingerprint {
    fn take(dirs: &GitDirs) -> Self {
        let mut files = Vec::new();
        for name in ["HEAD", "config.worktree", "reftable/tables.list"] {
            add_file(&mut files, dirs.own.join(name));
        }
        for name in [
            "HEAD",
            "packed-refs",
            "config",
            "shallow",
            "logs/refs/stash",
            "reftable/tables.list",
        ] {
            add_file(&mut files, dirs.common.join(name));
        }
        add_tree(&mut files, &dirs.common.join("refs"));
        if dirs.own != dirs.common {
            add_tree(&mut files, &dirs.own.join("refs"));
        }
        // The history includes the commits checked out in all worktrees.
        for worktree in entries(&dirs.common.join("worktrees")) {
            add_file(&mut files, worktree.join("HEAD"));
            add_file(&mut files, worktree.join("reftable/tables.list"));
        }
        Self(files)
    }
}

fn add_file(files: &mut Vec<(PathBuf, Option<Stamp>)>, path: PathBuf) {
    let stamp = Stamp::read(&path);
    files.push((path, stamp));
}

fn add_tree(files: &mut Vec<(PathBuf, Option<Stamp>)>, dir: &Path) {
    for path in entries(dir) {
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.is_dir() {
            add_tree(files, &path);
        } else {
            files.push((path, Some(Stamp::of(&metadata))));
        }
    }
}

/// The entries of `dir` in a stable order; empty when it does not exist.
fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    paths.sort_unstable();
    paths
}

#[cfg(test)]
mod tests;
