//! Core Git data structures for status, branches, and editor gutter markers.

use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;

/// High-level Git change classification for a single file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileChangeKind {
    /// Newly added to the index.
    Added,
    /// Modified relative to HEAD or index.
    Modified,
    /// Deleted from index or worktree.
    Deleted,
    /// Renamed from another path.
    Renamed,
    /// Copied from another path.
    Copied,
    /// Untracked file not yet added to Git.
    Untracked,
    /// Unmerged merge-conflict entry.
    Conflicted,
}

impl FileChangeKind {
    /// Single-letter Git status badge (`A`, `M`, `D`, `R`, `C`, `U`, `!`).
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Copied => "C",
            Self::Untracked => "U",
            Self::Conflicted => "!",
        }
    }
}

/// A file entry appearing in staged, unstaged, untracked, or conflicted Git lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    /// Repository-relative forward-slash path.
    pub path: String,
    /// Original path when renamed or copied.
    pub original_path: Option<String>,
    /// Classification of the change.
    pub kind: FileChangeKind,
    /// `true` when porcelain reported this path as a Git submodule (`S…` sub field).
    pub is_submodule: bool,
}

impl StatusEntry {
    /// Returns the original path that must also be restored in the index when unstaging this
    /// entry.
    ///
    /// Only [`FileChangeKind::Renamed`] pairs the staged destination with a staged deletion at
    /// `original_path`; [`FileChangeKind::Copied`] leaves the source intact in the index and must
    /// not restore it.
    #[must_use]
    pub fn unstage_original_path(&self) -> Option<&str> {
        if self.kind != FileChangeKind::Renamed {
            return None;
        }
        self.original_path
            .as_deref()
            .filter(|orig| !orig.is_empty() && *orig != self.path)
    }
}

/// Metadata for an initialized Git submodule discovered inside a parent repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmoduleInfo {
    /// Forward-slash path relative to the top-level workspace repository (e.g., `packages/shared`).
    pub rel_path: String,
    /// Canonical working-tree root directory of the submodule repository.
    pub root: PathBuf,
}

/// Metadata describing a local or remote Git branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchInfo {
    /// Short branch name (e.g., `main` or `origin/main`).
    pub name: String,
    /// `true` if this branch is currently checked out.
    pub is_current: bool,
    /// `true` if this is a remote-tracking branch.
    pub is_remote: bool,
    /// Optional upstream tracking branch name.
    pub upstream: Option<String>,
    /// `true` if the configured upstream ref no longer exists locally.
    pub upstream_gone: bool,
    /// Commits ahead of the locally fetched upstream tip.
    pub ahead: u32,
    /// Commits behind the locally fetched upstream tip.
    pub behind: u32,
    /// Subject line of the tip commit.
    pub last_commit_subject: String,
}

impl BranchInfo {
    /// Fully qualified branch ref, suitable as a Git revision argument.
    pub fn reference(&self) -> String {
        let namespace = if self.is_remote { "remotes" } else { "heads" };
        format!("refs/{namespace}/{}", self.name)
    }
}

/// Complete repository status snapshot for a project.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent Git status flags (detached, merge, rebase, unborn) read from the repository"
)]
pub struct RepoSummary {
    /// Canonical root directory of the Git repository.
    pub repo_root: PathBuf,
    /// Current branch name, or short commit OID when detached.
    pub branch: String,
    /// `true` when HEAD is detached.
    pub detached: bool,
    /// Optional upstream branch (e.g., `origin/main`).
    pub upstream: Option<String>,
    /// Commits ahead of upstream.
    pub ahead: u32,
    /// Commits behind upstream.
    pub behind: u32,
    /// Files with staged changes in the index.
    pub staged: Vec<StatusEntry>,
    /// Tracked files with unstaged working-tree changes.
    pub unstaged: Vec<StatusEntry>,
    /// New untracked files.
    pub untracked: Vec<StatusEntry>,
    /// Files with unresolved merge conflicts.
    pub conflicted: Vec<StatusEntry>,
    /// `true` while a merge is in progress (`MERGE_HEAD` present).
    pub in_merge: bool,
    /// `true` while a rebase is in progress.
    pub in_rebase: bool,
    /// `true` when the current branch has no commit yet (unborn `HEAD`).
    pub unborn: bool,
}

/// One entry from `git stash list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashEntry {
    /// Stash reference index (`0` for `stash@{0}`).
    pub index: u32,
    /// Object ID used to identify this entry even if reflog indices change.
    pub oid: String,
    /// Human-readable stash subject.
    pub message: String,
}

/// Options for [`crate::GitRepo::pull_with_options`], matching VS Code / Cursor `git pull`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullOptions {
    /// `Some(true)` passes `-r`, `Some(false)` passes `--no-rebase`, `None` respects Git config.
    pub rebase: Option<bool>,
    /// Pass `--autostash` so local edits are stashed before pull and reapplied after.
    pub auto_stash: bool,
    /// Pass `--tags` to fetch tags along with commits.
    pub tags: bool,
    /// Optional explicit remote name (e.g., `origin`).
    pub remote: Option<String>,
    /// Optional explicit remote branch name (e.g., `main`).
    pub branch: Option<String>,
}

/// Options for [`crate::GitRepo::sync_with_options`], matching VS Code / Cursor Sync.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Independent orthogonal git pull/push CLI flags (--autostash, --tags, --follow-tags, fetch_on_pull)"
)]
pub struct SyncOptions {
    /// `Some(true)` rebases during sync, `Some(false)` uses merge, `None` respects Git config.
    pub rebase: Option<bool>,
    /// Pass `--autostash` during the pull phase.
    pub auto_stash: bool,
    /// Fetch tags during the pull phase (`--tags`).
    pub pull_tags: bool,
    /// Push annotated tags during the push phase (`--follow-tags`).
    pub follow_tags: bool,
    /// Run `git fetch --all` before pulling.
    pub fetch_on_pull: bool,
}

/// Force-push mode for [`crate::GitRepo::push_with_options`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ForcePushMode {
    /// Normal fast-forward push.
    #[default]
    None,
    /// Safe force push (`--force-with-lease`).
    ForceWithLease,
    /// Safe force push (`--force-with-lease --force-if-includes`).
    ForceWithLeaseIfIncludes,
    /// Unconditional force push (`--force`).
    Force,
}

/// Options for [`crate::GitRepo::push_with_options`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PushOptions {
    /// Force-push strategy.
    pub force: ForcePushMode,
    /// Set upstream tracking (`-u`).
    pub set_upstream: bool,
    /// Push reachable annotated tags (`--follow-tags`).
    pub follow_tags: bool,
    /// Push all tags (`--tags`).
    pub tags: bool,
    /// Optional explicit remote name.
    pub remote: Option<String>,
    /// Optional explicit refspec (e.g., `refs/heads/main:refs/heads/main`).
    pub refspec: Option<String>,
}

/// Options for [`crate::GitRepo::fetch_with_options`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchOptions {
    /// Fetch all configured remotes (`--all`).
    pub all: bool,
    /// Prune deleted remote-tracking branches (`--prune`).
    pub prune: bool,
    /// Optional single remote name (used when `all` is `false`).
    pub remote: Option<String>,
}

impl Default for FetchOptions {
    fn default() -> Self {
        Self {
            all: true,
            prune: true,
            remote: None,
        }
    }
}

/// Options for [`crate::GitRepo::commit_with_options`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Independent orthogonal git commit CLI flags (stage-all, --amend, --allow-empty, --no-verify, --signoff)"
)]
pub struct CommitOptions {
    /// Commit message (may be empty when `amend` or merge-continue keeps the existing message).
    pub message: String,
    /// Stage all changes including untracked files before committing (Smart Commit).
    pub all: bool,
    /// Amend the tip commit (`--amend`).
    pub amend: bool,
    /// Allow creating a commit with no file changes (`--allow-empty`).
    pub empty: bool,
    /// Bypass pre-commit / commit-msg hooks (`--no-verify`).
    pub no_verify: bool,
    /// Append `Signed-off-by` trailer (`--signoff`).
    pub signoff: bool,
}

/// Options for [`crate::GitRepo::stash_push_with`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashOptions {
    /// Optional stash message (`-m`).
    pub message: Option<String>,
    /// Include untracked files (`-u`).
    pub include_untracked: bool,
    /// Stash only staged changes (`-S`).
    pub staged_only: bool,
}

impl Default for StashOptions {
    fn default() -> Self {
        Self {
            message: None,
            include_untracked: true,
            staged_only: false,
        }
    }
}

impl RepoSummary {
    /// `true` when the tip commit is already on the upstream: an upstream is configured and the
    /// branch has no commits ahead of it.
    pub const fn head_is_pushed(&self) -> bool {
        self.upstream.is_some() && self.ahead == 0
    }

    /// Total number of changed entries across all categories.
    pub const fn total_changes(&self) -> usize {
        self.staged.len() + self.unstaged.len() + self.untracked.len() + self.conflicted.len()
    }

    /// Expands staged entry paths into the literal repository-relative paths to restore in the
    /// index together.
    ///
    /// For each staged [`FileChangeKind::Renamed`] entry, includes both `path` and
    /// `original_path` so unstaging does not leave the source deletion staged. Staged
    /// [`FileChangeKind::Copied`] entries keep only `path` so the source file's staged state is
    /// untouched.
    pub fn unstage_paths_for<S: AsRef<str>>(&self, paths: &[S]) -> Vec<String> {
        let mut seen: HashSet<&str> = HashSet::with_capacity(paths.len());
        let mut resolved = Vec::with_capacity(paths.len());
        for path in paths {
            let rel_path = path.as_ref();
            if seen.insert(rel_path) {
                resolved.push(rel_path.to_owned());
            }
            if let Some(orig) = self
                .staged
                .iter()
                .find(|entry| entry.path == rel_path)
                .and_then(StatusEntry::unstage_original_path)
                && seen.insert(orig)
            {
                resolved.push(orig.to_owned());
            }
        }
        resolved
    }
}

/// Line-level change type displayed in the editor gutter strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GutterChangeKind {
    /// Newly added line(s).
    Added,
    /// Modified line(s) replacing previous lines.
    Modified,
    /// Deletion boundary where one or more lines were removed.
    Deleted,
}

/// A gutter decoration mark positioned by UTF-8 byte offsets in the current document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GutterMark {
    /// Visual category of the gutter mark.
    pub kind: GutterChangeKind,
    /// Half-open UTF-8 byte range in the current document text.
    ///
    /// Empty ranges (`offset..offset`) denote a deletion boundary between lines.
    pub byte_range: Range<usize>,
}

/// Resolved author identity used for commits (`user.name` / `user.email`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GitIdentity {
    /// `user.name` value (empty when unset).
    pub name: String,
    /// `user.email` value (empty when unset).
    pub email: String,
}

impl GitIdentity {
    /// `true` when both name and email are non-empty after trimming.
    pub fn is_complete(&self) -> bool {
        !self.name.trim().is_empty() && !self.email.trim().is_empty()
    }

    /// Short display label for status bars (`Name <email>` or whichever part is set).
    pub fn display_label(&self) -> String {
        let name = self.name.trim();
        let email = self.email.trim();
        match (name.is_empty(), email.is_empty()) {
            (true, true) => String::from("No Git identity"),
            (false, true) => name.to_owned(),
            (true, false) => email.to_owned(),
            (false, false) => format!("{name} <{email}>"),
        }
    }
}

/// Old/new raw bytes for a Git image change (working tree, index, or `HEAD`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImageDiffBytes {
    /// Previous side (`HEAD` / index). `None` when the image was added.
    pub old: Option<Vec<u8>>,
    /// New side (index / working tree). `None` when the image was deleted.
    pub new: Option<Vec<u8>>,
}

impl ImageDiffBytes {
    /// Returns `true` when neither side has bytes.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.old.is_none() && self.new.is_none()
    }

    /// Returns `true` when both sides are present and identical, or both missing.
    #[must_use]
    pub fn sides_equal(&self) -> bool {
        match (&self.old, &self.new) {
            (Some(old), Some(new)) => old == new,
            (None, None) => true,
            _ => false,
        }
    }
}

/// Compact Git status and line-delta summary for a single repository-relative path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileDiffStat {
    /// High-level Git change classification (`Added`, `Modified`, `Deleted`, `Untracked`, `Conflicted`).
    pub kind: FileChangeKind,
    /// Number of added lines relative to `HEAD` (or total lines for an untracked text file).
    pub additions: usize,
    /// Number of deleted lines relative to `HEAD`.
    pub deletions: usize,
    /// `true` when Git reported binary content (`-\t-`) or the untracked file contains NUL bytes.
    pub is_binary: bool,
    /// `true` when the file currently has unstaged working-tree changes.
    pub has_unstaged: bool,
    /// `true` when the file currently has staged index changes.
    pub has_staged: bool,
}

/// One commit row for the History / Graph panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitNode {
    /// Full commit object id.
    pub hash: String,
    /// Abbreviated hash suitable for UI rows.
    pub short_hash: String,
    /// Parent commit hashes (empty for root commits).
    pub parents: Vec<String>,
    /// Decoration attached to this commit (`HEAD`, branch names, tags).
    pub refs: Vec<String>,
    /// First line of the commit message.
    pub subject: String,
    /// Author display name.
    pub author: String,
    /// Author timestamp as Unix seconds.
    pub timestamp: i64,
    /// ASCII graph column fragment from `git log --graph` (may be empty).
    pub graph: String,
}

#[cfg(test)]
mod tests {
    use super::ImageDiffBytes;

    #[test]
    fn image_diff_bytes_empty_and_equal_helpers() {
        assert!(ImageDiffBytes::default().is_empty());
        assert!(ImageDiffBytes::default().sides_equal());
        assert!(
            !ImageDiffBytes {
                old: None,
                new: Some(vec![1]),
            }
            .sides_equal()
        );
        assert!(
            ImageDiffBytes {
                old: Some(vec![1, 2]),
                new: Some(vec![1, 2]),
            }
            .sides_equal()
        );
        assert!(
            !ImageDiffBytes {
                old: Some(vec![1]),
                new: Some(vec![2]),
            }
            .sides_equal()
        );
    }
}
