mod changed;

use super::GitRepo;
use super::refs::GitDirs;
use std::path::{Path, PathBuf};

pub(super) use changed::StatusCache;

use crate::parser::parse_porcelain_v2_z;
use crate::{GitError, RepoSummary};

impl GitRepo {
    /// Queries the full repository status snapshot (branch, ahead/behind, staged/unstaged/untracked).
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git status` fails.
    pub fn status(&self) -> Result<RepoSummary, GitError> {
        let reading = self.status_cache.begin(&self.root);
        match self.run_git(&["status", "--porcelain=v2", "--branch", "-z", "-uall"]) {
            Ok(stdout) => {
                let summary = self.parse_status(&stdout);
                self.status_cache.finish(reading, &stdout, &summary);
                Ok(summary)
            }
            Err(err) => {
                self.status_cache.forget();
                Err(err)
            }
        }
    }

    /// The summary of a `git status` output, with a merge or rebase in progress.
    fn parse_status(&self, stdout: &[u8]) -> RepoSummary {
        let mut summary = parse_porcelain_v2_z(self.root.clone(), stdout);
        // This runs after every save, so a local repository is checked without starting Git again.
        if let Some(dirs) = GitDirs::of(&self.root) {
            let exists = |name: &str| dirs.own.join(name).exists();
            summary.in_merge = exists("MERGE_HEAD");
            summary.in_rebase = exists("rebase-merge") || exists("rebase-apply");
        } else {
            summary.in_merge = self.rev_exists("MERGE_HEAD");
            summary.in_rebase =
                self.git_path_exists("rebase-merge") || self.git_path_exists("rebase-apply");
        }
        summary
    }

    /// Returns `true` when `git rev-parse -q --verify <rev>` succeeds.
    pub(super) fn rev_exists(&self, rev: &str) -> bool {
        let mut command = super::new_git_command();
        command
            .arg("-C")
            .arg(&self.root)
            .args(["rev-parse", "-q", "--verify", rev]);
        super::git_output(command).is_ok_and(|out| out.status.success())
    }

    /// Returns `true` when a path under `.git` (see [`GitRepo::git_dir_path`]) exists.
    fn git_path_exists(&self, name: &str) -> bool {
        self.git_dir_path(name)
            .is_some_and(|path| super::remote::exists(&path))
    }

    /// The path of a file under `.git` (via `rev-parse --git-path`), on the repository's host.
    pub(super) fn git_dir_path(&self, name: &str) -> Option<PathBuf> {
        let stdout = self.run_git(&["rev-parse", "--git-path", name]).ok()?;
        let rel = String::from_utf8_lossy(&stdout).trim().to_owned();
        if rel.is_empty() {
            return None;
        }
        Some(match creso_ssh::host_of(&self.root) {
            Some(host) if rel.starts_with('/') => creso_ssh::encode(host, &rel),
            _ if Path::new(&rel).is_absolute() => PathBuf::from(rel),
            _ => self.root.join(rel),
        })
    }
}
