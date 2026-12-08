use std::time::Duration;

use super::GitRepo;
use crate::{
    FetchOptions, ForcePushMode, GitError, GitErrorCode, PullMode, PullOptions, PushOptions,
    SyncOptions,
};

impl GitRepo {
    /// Fetches updates from all configured remotes with pruning.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git fetch` fails.
    pub fn fetch(&self) -> Result<(), GitError> {
        self.fetch_with_options(&FetchOptions::default())
    }

    /// Fetches the current branch's upstream tip, aborting if `timeout` elapses.
    ///
    /// Intended for frequent periodic background refreshes so a stalled remote cannot block
    /// interactive Git actions. Uses a narrow upstream fetch (not `fetch --all`) so remotes that
    /// publish sibling refs differing only by casing do not fail ahead/behind updates on
    /// case-insensitive filesystems (typical on macOS).
    ///
    /// When the current branch has no upstream, this is a no-op success.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git fetch` fails or exceeds `timeout`.
    pub fn fetch_background(&self, timeout: Duration) -> Result<(), GitError> {
        let Some((remote, merge_ref)) = self.current_branch_upstream_parts()? else {
            return Ok(());
        };
        let branch = merge_ref
            .strip_prefix("refs/heads/")
            .unwrap_or(merge_ref.as_str());
        self.run_git_with_timeout(&["fetch", remote.as_str(), branch], timeout)?;
        Ok(())
    }

    /// Fetches all remotes with pruning, aborting if `timeout` elapses.
    ///
    /// Used for infrequent background refreshes and when opening the branch picker so ahead/behind
    /// markers for non-current branches stay reasonably fresh without hammering `fetch --all`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git fetch` fails or exceeds `timeout`.
    pub fn fetch_all_background(&self, timeout: Duration) -> Result<(), GitError> {
        self.run_git_with_timeout(&["fetch", "--all", "--prune"], timeout)?;
        Ok(())
    }

    /// Fetches updates using explicit [`FetchOptions`].
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git fetch` fails.
    pub fn fetch_with_options(&self, options: &FetchOptions) -> Result<(), GitError> {
        let mut args: Vec<&str> = vec!["fetch"];
        if options.all {
            args.push("--all");
        }
        if options.prune {
            args.push("--prune");
        }
        if !options.all
            && let Some(remote) = options.remote.as_deref().filter(|r| !r.trim().is_empty())
        {
            args.push(remote);
        }
        self.run_git_network(&args)?;
        Ok(())
    }

    /// Pulls updates for the current branch using Git's configured pull strategy.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git pull` fails.
    pub fn pull(&self) -> Result<String, GitError> {
        self.pull_with_options(&PullOptions::default())
    }

    /// Pulls updates for the current branch using `mode`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git pull` fails.
    pub fn pull_with(&self, mode: PullMode) -> Result<String, GitError> {
        let stdout = match mode {
            PullMode::Merge => {
                self.run_git_network(&["pull", "--no-rebase", "--ff", "--no-edit"])?
            }
            PullMode::FfOnly => self.run_git_network(&["pull", "--ff-only"])?,
            PullMode::Rebase => self.run_git_network(&["pull", "--rebase"])?,
        };
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }

    /// Pulls updates using VS Code / Cursor-compatible [`PullOptions`].
    ///
    /// Runs `git pull [--tags] [--autostash] [-r | --no-rebase] [<remote> <branch>]`
    /// so Git's user configuration (`pull.rebase`, `pull.ff`, etc.) is respected unless
    /// explicitly overridden in `options`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git pull` fails.
    pub fn pull_with_options(&self, options: &PullOptions) -> Result<String, GitError> {
        let mut args: Vec<&str> = vec!["pull"];
        if options.tags {
            args.push("--tags");
        }
        if options.auto_stash {
            args.push("--autostash");
        }
        match options.rebase {
            Some(true) => args.push("-r"),
            Some(false) => args.push("--no-rebase"),
            None => {}
        }

        let resolved_upstream = if options.remote.is_none() && options.branch.is_none() {
            self.current_branch_upstream_parts()?
        } else {
            None
        };

        let remote_ref = options
            .remote
            .as_deref()
            .or_else(|| resolved_upstream.as_ref().map(|(r, _)| r.as_str()));
        let branch_ref = options
            .branch
            .as_deref()
            .or_else(|| resolved_upstream.as_ref().map(|(_, b)| b.as_str()));

        if let (Some(remote), Some(branch)) = (remote_ref, branch_ref) {
            let short_branch = branch.strip_prefix("refs/heads/").unwrap_or(branch);
            if !remote.trim().is_empty() && !short_branch.trim().is_empty() {
                args.push(remote);
                args.push(short_branch);
            }
        }

        let stdout = self.run_git_network(&args)?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }

    /// Synchronizes the current branch with its upstream using default [`SyncOptions`].
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if pulling, publishing, or pushing fails.
    pub fn sync(&self) -> Result<(), GitError> {
        self.sync_with_options(&SyncOptions::default(), None)
    }

    /// Syncs only if `expected` is still the checked-out branch, using default [`SyncOptions`].
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if the branch differs or syncing fails.
    pub fn sync_branch(&self, expected: &str) -> Result<(), GitError> {
        self.sync_with_options(&SyncOptions::default(), Some(expected))
    }

    /// Synchronizes the current branch matching VS Code / Cursor behavior:
    ///
    /// 1. If the branch has no upstream yet, publishes it to the default remote (`git push -u`).
    /// 2. Optionally fetches all remotes when `options.fetch_on_pull` is set.
    /// 3. Pulls via `git pull` (updating the remote-tracking ref cleanly without a `FETCH_HEAD` race).
    /// 4. Pushes **only** when `ahead > 0` after the pull.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if the branch changed, a merge/rebase is in progress, no remotes exist,
    /// or `git pull` / `git push` fails.
    pub fn sync_with_options(
        &self,
        options: &SyncOptions,
        expected_branch: Option<&str>,
    ) -> Result<(), GitError> {
        let status = self.status()?;
        if expected_branch.is_some_and(|branch| status.detached || status.branch != branch) {
            return Err(sync_branch_changed());
        }
        if status.detached {
            return Err(GitError::custom(
                "sync",
                "Cannot sync a detached HEAD. Check out a branch first.",
                GitErrorCode::NoUpstreamBranch,
            ));
        }
        if status.in_merge || status.in_rebase || !status.conflicted.is_empty() {
            return Err(GitError::custom(
                "sync",
                "Finish the current Git operation before syncing.",
                GitErrorCode::Conflict,
            ));
        }

        // VS Code / Cursor parity: syncing a local branch with no upstream publishes it.
        if status.upstream.is_none() {
            let remote = self.default_publish_remote()?;
            self.publish(Some(&remote))?;
            return Ok(());
        }

        let remote = self.config_value(&format!("branch.{}.remote", status.branch))?;
        let merge_ref = self.config_value(&format!("branch.{}.merge", status.branch))?;
        if remote.is_empty() || merge_ref.is_empty() {
            let fallback_remote = self.default_publish_remote()?;
            self.publish(Some(&fallback_remote))?;
            return Ok(());
        }

        if options.fetch_on_pull {
            self.fetch_with_options(&FetchOptions {
                all: true,
                prune: false,
                remote: None,
            })?;
        }

        let short_upstream = merge_ref.strip_prefix("refs/heads/").unwrap_or(&merge_ref);
        self.ensure_sync_branch(&status.branch)?;
        self.pull_with_options(&PullOptions {
            rebase: options.rebase,
            auto_stash: options.auto_stash,
            tags: options.pull_tags,
            remote: Some(remote.clone()),
            branch: Some(short_upstream.to_owned()),
        })?;

        self.ensure_sync_branch(&status.branch)?;
        let after_pull = self.status()?;
        if after_pull.ahead > 0 {
            let refspec = format!("refs/heads/{}:{merge_ref}", status.branch);
            self.push_with_options(&PushOptions {
                force: ForcePushMode::None,
                set_upstream: false,
                follow_tags: options.follow_tags,
                tags: false,
                remote: Some(remote),
                refspec: Some(refspec),
            })?;
        }

        Ok(())
    }

    /// Checks whether the current branch looks like it was rebased relative to its upstream.
    ///
    /// Mirrors VS Code / Cursor's `checkIfMaybeRebased`: runs
    /// `git log --oneline --cherry <branch>...<branch>@{upstream} --` and returns `true`
    /// when any commit line begins with `=` (equivalent patch already exists upstream).
    ///
    /// # Errors
    ///
    /// Returns [`GitError::Io`] only if spawning `git` fails at the OS level.
    pub fn check_if_maybe_rebased(&self, branch: &str) -> Result<bool, GitError> {
        let range = format!("{branch}...{branch}@{{upstream}}");
        match self.run_git(&["log", "--oneline", "--cherry", &range, "--"]) {
            Ok(stdout) => {
                let text = String::from_utf8_lossy(&stdout);
                Ok(text.lines().any(|line| line.starts_with('=')))
            }
            Err(GitError::CommandFailed { .. }) => Ok(false),
            Err(other) => Err(other),
        }
    }

    /// Deletes a local Git tag (`git tag -d <tag>`), used for tag-conflict recovery during pull.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if deleting the tag fails.
    pub fn delete_local_tag(&self, tag: &str) -> Result<(), GitError> {
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            return Err(GitError::InvalidBranchName(tag.to_owned()));
        }
        self.run_git(&["tag", "-d", trimmed])?;
        Ok(())
    }

    /// Pushes the current branch to its configured upstream.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git push` fails.
    pub fn push(&self) -> Result<String, GitError> {
        self.push_with_options(&PushOptions::default())
    }

    /// Pushes using explicit [`PushOptions`] (including force-with-lease, tags, and refspecs).
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git push` fails.
    pub fn push_with_options(&self, options: &PushOptions) -> Result<String, GitError> {
        let mut args: Vec<&str> = vec!["push"];
        match options.force {
            ForcePushMode::None => {}
            ForcePushMode::ForceWithLease => args.push("--force-with-lease"),
            ForcePushMode::ForceWithLeaseIfIncludes => {
                args.push("--force-with-lease");
                args.push("--force-if-includes");
            }
            ForcePushMode::Force => args.push("--force"),
        }
        if options.set_upstream {
            args.push("-u");
        }
        if options.follow_tags {
            args.push("--follow-tags");
        }
        if options.tags {
            args.push("--tags");
        }

        // When no explicit remote/refspec is supplied and upstream is configured, pass
        // `<remote> refs/heads/<branch>:<merge_ref>` like VS Code so `push.default=nothing` works.
        let resolved = if options.remote.is_none()
            && options.refspec.is_none()
            && !options.set_upstream
            && !options.tags
        {
            self.current_branch_push_target()?
        } else {
            None
        };

        let remote_ref = options
            .remote
            .as_deref()
            .or_else(|| resolved.as_ref().map(|(r, _)| r.as_str()));
        let refspec_ref = options
            .refspec
            .as_deref()
            .or_else(|| resolved.as_ref().map(|(_, s)| s.as_str()));

        if let Some(remote) = remote_ref.filter(|r| !r.trim().is_empty()) {
            args.push(remote);
            if let Some(refspec) = refspec_ref.filter(|s| !s.trim().is_empty()) {
                args.push(refspec);
            }
        }

        let stdout = self.run_git_network(&args)?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }

    /// Publishes the current branch (`git push -u <remote> HEAD`), defaulting to `origin` or the sole remote.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if no remote is configured or push fails.
    pub fn publish(&self, remote: Option<&str>) -> Result<String, GitError> {
        let remote_name = match remote {
            Some(name) if !name.trim().is_empty() => name.to_owned(),
            _ => self.default_publish_remote()?,
        };
        let stdout = self.run_git_network(&["push", "-u", &remote_name, "HEAD"])?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }

    fn default_publish_remote(&self) -> Result<String, GitError> {
        let remotes = self.list_remotes()?;
        if remotes.iter().any(|r| r == "origin") {
            return Ok(String::from("origin"));
        }
        if let Some(first) = remotes.into_iter().next() {
            return Ok(first);
        }
        Err(GitError::custom(
            "push",
            "Your repository has no remotes configured to publish to.",
            GitErrorCode::RemoteConnectionError,
        ))
    }

    fn current_branch_upstream_parts(&self) -> Result<Option<(String, String)>, GitError> {
        let status = self.status()?;
        if status.detached || status.upstream.is_none() {
            return Ok(None);
        }
        let remote = self.config_value(&format!("branch.{}.remote", status.branch))?;
        let merge_ref = self.config_value(&format!("branch.{}.merge", status.branch))?;
        if remote.is_empty() || merge_ref.is_empty() {
            return Ok(None);
        }
        Ok(Some((remote, merge_ref)))
    }

    fn current_branch_push_target(&self) -> Result<Option<(String, String)>, GitError> {
        let status = self.status()?;
        if status.detached || status.upstream.is_none() {
            return Ok(None);
        }
        let remote = self.config_value(&format!("branch.{}.remote", status.branch))?;
        let merge_ref = self.config_value(&format!("branch.{}.merge", status.branch))?;
        if remote.is_empty() || merge_ref.is_empty() {
            return Ok(None);
        }
        let refspec = format!("refs/heads/{}:{merge_ref}", status.branch);
        Ok(Some((remote, refspec)))
    }

    fn ensure_sync_branch(&self, branch: &str) -> Result<(), GitError> {
        let current = self.run_git(&["rev-parse", "--symbolic-full-name", "HEAD"])?;
        let expected = format!("refs/heads/{branch}");
        if String::from_utf8_lossy(&current).trim_end() != expected {
            return Err(sync_branch_changed());
        }
        Ok(())
    }
}

fn sync_branch_changed() -> GitError {
    GitError::custom(
        "sync",
        "The current branch changed. Start Sync again from the desired branch.",
        GitErrorCode::Unknown,
    )
}
