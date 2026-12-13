use super::GitRepo;
use crate::parser::parse_branches;
use crate::{BranchInfo, GitError};

impl GitRepo {
    /// Lists local and remote branches sorted with the active branch first.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git for-each-ref` fails.
    pub fn branches(&self) -> Result<Vec<BranchInfo>, GitError> {
        let stdout = self.run_git(&[
            "for-each-ref",
            "--sort=-committerdate",
            "--sort=-HEAD",
            "--format=%(HEAD)%09%(refname)%09%(upstream)%09%(upstream:track,nobracket)%09%(symref)%09%(contents:subject)",
            "refs/heads",
            "refs/remotes",
        ])?;

        Ok(parse_branches(&stdout))
    }

    /// Switches the working tree to an existing branch.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if switching fails (e.g., conflicting local edits).
    pub fn switch_branch(&self, branch: &str) -> Result<(), GitError> {
        let trimmed = branch.trim();
        if trimmed.is_empty() {
            return Err(GitError::InvalidBranchName(branch.to_owned()));
        }
        self.run_git(&["switch", "--", trimmed])?;
        Ok(())
    }

    /// Creates and switches to a local branch tracking the given remote ref.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] for invalid remote refs or if Git cannot create the local branch.
    pub fn switch_remote_branch(&self, reference: &str) -> Result<(), GitError> {
        if !reference.starts_with("refs/remotes/") {
            return Err(GitError::InvalidBranchName(reference.to_owned()));
        }
        self.run_git(&["switch", "--track", "--", reference])?;
        Ok(())
    }

    /// Creates a new local branch from `start_point` (or `HEAD` when `None`) and switches to it.
    ///
    /// `start_point` may be a local branch, remote-tracking ref (`origin/main`), or commit hash.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if the branch name is invalid or creation fails.
    pub fn create_and_switch_branch_from(
        &self,
        branch: &str,
        start_point: Option<&str>,
    ) -> Result<(), GitError> {
        let trimmed = branch.trim();
        if trimmed.is_empty() || trimmed.contains(' ') {
            return Err(GitError::InvalidBranchName(branch.to_owned()));
        }
        match start_point.map(str::trim).filter(|s| !s.is_empty()) {
            Some(start) => {
                self.run_git(&["switch", "--no-track", "-c", trimmed, "--", start])?;
            }
            None => {
                self.run_git(&["switch", "-c", trimmed])?;
            }
        }
        Ok(())
    }

    /// Deletes a local branch. Refuses to delete the currently checked-out branch.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] when the name is invalid, current, or deletion fails.
    pub fn delete_branch(&self, branch: &str, force: bool) -> Result<(), GitError> {
        let trimmed = branch.trim();
        if trimmed.is_empty() || trimmed.contains(' ') {
            return Err(GitError::InvalidBranchName(branch.to_owned()));
        }
        let summary = self.status()?;
        if !summary.detached && summary.branch == trimmed {
            return Err(GitError::CannotDeleteCurrentBranch(trimmed.to_owned()));
        }
        let flag = if force { "-D" } else { "-d" };
        self.run_git(&["branch", flag, trimmed])?;
        Ok(())
    }

    /// Deletes a branch on its remote (`git push --delete`) and drops the local
    /// remote-tracking ref.
    ///
    /// `remote_branch` is the remote-tracking name as listed by [`Self::branches`]
    /// (for example `origin/feature/server`).
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] when the name is invalid, no matching remote is
    /// configured, or the push fails, stalls, or is cancelled (it runs as a
    /// watched network command).
    pub fn delete_remote_branch(&self, remote_branch: &str) -> Result<(), GitError> {
        let trimmed = remote_branch.trim();
        if trimmed.is_empty() || trimmed.contains(' ') {
            return Err(GitError::InvalidBranchName(remote_branch.to_owned()));
        }
        let remotes = self.list_remotes()?;
        let Some((remote, branch)) = split_remote_tracking_name(trimmed, &remotes) else {
            return Err(GitError::InvalidBranchName(remote_branch.to_owned()));
        };
        if branch == "HEAD" {
            return Err(GitError::InvalidBranchName(remote_branch.to_owned()));
        }
        self.run_git_network(&["push", "--delete", "--", remote, branch])?;
        Ok(())
    }

    /// Configured remote names (`git remote`), one per line.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git remote` fails.
    pub fn list_remotes(&self) -> Result<Vec<String>, GitError> {
        let stdout = self.run_git(&["remote"])?;
        Ok(String::from_utf8_lossy(&stdout)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// Remote URLs and `gh repo set-default` choices as `git config` prints them
    /// (`remote.<name>.url <url>` and `remote.<name>.gh-resolved <value>`, one per line).
    ///
    /// Reads only the local configuration: no network access. Empty when no remote is set.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git config` fails for another reason than finding no key.
    pub fn remote_settings(&self) -> Result<String, GitError> {
        match self.run_git(&["config", "--get-regexp", r"^remote\..*\.(url|gh-resolved)$"]) {
            Ok(stdout) => Ok(String::from_utf8_lossy(&stdout).into_owned()),
            // `git config --get-regexp` exits with 1 and prints nothing when no key matches.
            Err(GitError::CommandFailed { stdout, stderr, .. })
                if stdout.is_empty() && stderr.is_empty() =>
            {
                Ok(String::new())
            }
            Err(err) => Err(err),
        }
    }
}

/// Splits a remote-tracking name (`origin/feat`) into `(remote, branch)`.
///
/// When multiple remotes match as a prefix, the longest remote name wins so
/// remotes like `company/origin` still parse correctly.
pub(crate) fn split_remote_tracking_name<'a>(
    name: &'a str,
    remotes: &'a [String],
) -> Option<(&'a str, &'a str)> {
    remotes
        .iter()
        .filter_map(|remote| {
            name.strip_prefix(remote.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
                .filter(|branch| !branch.is_empty())
                .map(|branch| (remote.as_str(), branch))
        })
        .max_by_key(|(remote, _)| remote.len())
}

#[cfg(test)]
mod split_remote_tests {
    use super::split_remote_tracking_name;

    fn remotes(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn splits_simple_and_nested_branch_names() {
        let remotes = remotes(&["origin"]);
        assert_eq!(
            split_remote_tracking_name("origin/main", &remotes),
            Some(("origin", "main"))
        );
        assert_eq!(
            split_remote_tracking_name("origin/feature/server", &remotes),
            Some(("origin", "feature/server"))
        );
    }

    #[test]
    fn prefers_longest_matching_remote() {
        let remotes = remotes(&["origin", "company/origin"]);
        assert_eq!(
            split_remote_tracking_name("company/origin/feat", &remotes),
            Some(("company/origin", "feat"))
        );
    }

    #[test]
    fn rejects_unknown_or_incomplete_names() {
        let remotes = remotes(&["origin"]);
        assert_eq!(split_remote_tracking_name("upstream/main", &remotes), None);
        assert_eq!(split_remote_tracking_name("origin", &remotes), None);
        assert_eq!(split_remote_tracking_name("origin/", &remotes), None);
    }
}

#[cfg(test)]
mod remote_settings_tests {
    use std::error::Error;
    use std::process::Command;

    use tempfile::tempdir;

    use crate::GitRepo;

    fn git(dir: &std::path::Path, args: &[&str]) -> Result<(), Box<dyn Error>> {
        let status = Command::new("git").arg("-C").arg(dir).args(args).status()?;
        if !status.success() {
            return Err(format!("git {args:?} failed").into());
        }
        Ok(())
    }

    #[test]
    fn lists_remote_urls_and_gh_defaults() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        git(temp.path(), &["init", "-b", "main"])?;
        let repo = GitRepo::discover(temp.path())?;
        assert_eq!(repo.remote_settings()?, "");

        git(
            temp.path(),
            &["remote", "add", "origin", "git@github.com:octo/fork.git"],
        )?;
        git(
            temp.path(),
            &["remote", "add", "upstream", "https://github.com/octo/app"],
        )?;
        git(
            temp.path(),
            &["config", "remote.upstream.gh-resolved", "base"],
        )?;
        let settings = repo.remote_settings()?;
        assert!(settings.contains("remote.origin.url git@github.com:octo/fork.git"));
        assert!(settings.contains("remote.upstream.url https://github.com/octo/app"));
        assert!(settings.contains("remote.upstream.gh-resolved base"));
        assert!(!settings.contains(".fetch "));
        Ok(())
    }
}
