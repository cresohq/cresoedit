use super::{GitRepo, literal_pathspec};

use crate::GitError;

/// One side of a merge conflict.
#[derive(Clone, Copy)]
enum ConflictSide {
    Ours,
    Theirs,
}

impl ConflictSide {
    const fn checkout_flag(self) -> &'static str {
        match self {
            Self::Ours => "--ours",
            Self::Theirs => "--theirs",
        }
    }

    /// The index stage that holds this side's version of an unmerged path.
    const fn stage(self) -> &'static [u8] {
        match self {
            Self::Ours => b"2",
            Self::Theirs => b"3",
        }
    }
}

impl GitRepo {
    /// Resolves an unmerged path with our version: checks it out and stages it, or removes the
    /// file when our side deleted it.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if checkout, removal, or staging fails.
    pub fn checkout_ours(&self, rel_path: &str) -> Result<(), GitError> {
        self.take_conflict_side(rel_path, ConflictSide::Ours)
    }

    /// Resolves an unmerged path with their version: checks it out and stages it, or removes the
    /// file when their side deleted it.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if checkout, removal, or staging fails.
    pub fn checkout_theirs(&self, rel_path: &str) -> Result<(), GitError> {
        self.take_conflict_side(rel_path, ConflictSide::Theirs)
    }

    fn take_conflict_side(&self, rel_path: &str, side: ConflictSide) -> Result<(), GitError> {
        let pathspec = literal_pathspec(rel_path);
        if self.conflict_side_deleted(rel_path, side)? {
            // `git checkout --ours/--theirs` fails for a side without a version of the file.
            self.run_git(&["rm", "--quiet", "--force", "--", &pathspec])?;
            return Ok(());
        }
        self.run_git(&["checkout", side.checkout_flag(), "--", &pathspec])?;
        self.stage_file(rel_path)
    }

    /// Whether `rel_path` is unmerged and `side` has no version of it (modify/delete conflict).
    fn conflict_side_deleted(&self, rel_path: &str, side: ConflictSide) -> Result<bool, GitError> {
        let listed = self.run_git(&[
            "ls-files",
            "--unmerged",
            "-z",
            "--full-name",
            "--",
            &literal_pathspec(rel_path),
        ])?;
        let stages = unmerged_stages(&listed, rel_path);
        Ok(!stages.is_empty() && !stages.contains(&side.stage()))
    }

    /// Writes `content` into `rel_path` inside the worktree and stages the file.
    ///
    /// Used after interactive conflict resolution to persist the resolved text.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if the path escapes the repo, writing fails, or staging fails.
    pub fn write_and_stage(
        &self,
        rel_path: &str,
        content: impl AsRef<[u8]>,
    ) -> Result<(), GitError> {
        let full = self.resolve_inside_repo(rel_path)?;
        super::remote::write_file(&full, content.as_ref())?;
        self.stage_file(rel_path)?;
        Ok(())
    }

    /// Merges `branch` into the current HEAD.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if merge fails (including conflicts).
    pub fn merge_branch(&self, branch: &str) -> Result<String, GitError> {
        let trimmed = branch.trim();
        if trimmed.is_empty() {
            return Err(GitError::InvalidBranchName(branch.to_owned()));
        }
        let stdout = self.run_git(&["merge", "--no-edit", "--no-autostash", "--", trimmed])?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }

    /// Merges a source ref only while the expected destination branch is checked out.
    ///
    /// # Errors
    ///
    /// Returns an error if the destination changed or Git cannot merge the source.
    pub fn merge_into_branch(&self, source: &str, destination: &str) -> Result<String, GitError> {
        let status = self.status()?;
        if status.detached || status.branch != destination {
            return Err(GitError::custom(
                "merge",
                format!(
                    "The current branch changed. Open Merge again to merge into {destination}."
                ),
                crate::GitErrorCode::Unknown,
            ));
        }
        self.merge_branch(source)
    }

    /// Rebases the current branch onto `onto`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if rebase fails (including conflicts).
    pub fn rebase_onto(&self, onto: &str) -> Result<String, GitError> {
        let trimmed = onto.trim();
        if trimmed.is_empty() {
            return Err(GitError::InvalidBranchName(onto.to_owned()));
        }
        let stdout = self.run_git(&["rebase", trimmed])?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }

    /// Aborts an in-progress merge.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if abort fails.
    pub fn abort_merge(&self) -> Result<(), GitError> {
        self.run_git(&["merge", "--abort"])?;
        Ok(())
    }

    /// Aborts an in-progress rebase.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if abort fails.
    pub fn abort_rebase(&self) -> Result<(), GitError> {
        self.run_git(&["rebase", "--abort"])?;
        Ok(())
    }

    /// Continues an in-progress rebase after conflicts are resolved.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if continue fails.
    pub fn continue_rebase(&self) -> Result<String, GitError> {
        let stdout = self.run_git(&["rebase", "--continue"])?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }
}

/// The index stages listed for `rel_path` in `git ls-files --unmerged -z` output
/// (`<mode> <object> <stage>\t<path>\0`).
fn unmerged_stages<'a>(listed: &'a [u8], rel_path: &str) -> Vec<&'a [u8]> {
    listed
        .split(|byte| *byte == 0)
        .filter_map(|entry| {
            let tab = entry.iter().position(|byte| *byte == b'\t')?;
            let (info, path) = entry.split_at_checked(tab)?;
            // A directory of the same name lists its own files.
            if path.strip_prefix(b"\t")? != rel_path.as_bytes() {
                return None;
            }
            info.rsplit(|byte| *byte == b' ').next()
        })
        .collect()
}

#[cfg(test)]
mod tests;
