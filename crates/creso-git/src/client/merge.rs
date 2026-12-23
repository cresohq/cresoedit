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

    /// Stages `content` (the encoded file) as the resolved version of the unmerged `rel_path`.
    ///
    /// Takes the content itself instead of the file on disk, so a save that lands meanwhile
    /// (for example after an undo) is never staged unchecked. Git's clean filters (line endings,
    /// LFS) apply as with `git add`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if the path is not in the index or Git cannot store the content.
    pub fn stage_resolved(&self, rel_path: &str, content: &[u8]) -> Result<(), GitError> {
        let listed = self.run_git(&[
            "ls-files",
            "--stage",
            "-z",
            "--full-name",
            "--",
            &literal_pathspec(rel_path),
        ])?;
        let Some(mode) = resolved_mode(&listed, rel_path) else {
            return Err(GitError::custom(
                "add",
                format!("{rel_path} is not in the index any more."),
                crate::GitErrorCode::Unknown,
            ));
        };
        let path_arg = format!("--path={rel_path}");
        let stored = self.run_git_stdin(&["hash-object", "-w", "--stdin", &path_arg], content)?;
        let object = String::from_utf8_lossy(&stored).trim().to_owned();
        let entry = format!("{mode},{object},{rel_path}");
        // A merged entry replaces all unmerged entries of the path.
        self.run_git(&["update-index", "--add", "--cacheinfo", &entry])?;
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

/// The index stages listed for `rel_path` in `git ls-files --unmerged -z` output.
fn unmerged_stages<'a>(listed: &'a [u8], rel_path: &str) -> Vec<&'a [u8]> {
    index_entries(listed, rel_path)
        .filter_map(|info| info.rsplit(|byte| *byte == b' ').next())
        .collect()
}

/// The `<mode> <object> <stage>` parts of the entries of `rel_path` in `git ls-files --stage -z`
/// output (`<mode> <object> <stage>\t<path>\0`).
fn index_entries<'a>(listed: &'a [u8], rel_path: &str) -> impl Iterator<Item = &'a [u8]> {
    listed.split(|byte| *byte == 0).filter_map(move |entry| {
        let tab = entry.iter().position(|byte| *byte == b'\t')?;
        let (info, path) = entry.split_at_checked(tab)?;
        // A directory of the same name lists its own files.
        (path.strip_prefix(b"\t")? == rel_path.as_bytes()).then_some(info)
    })
}

/// The file mode of the resolved `rel_path`: the one a side changed, otherwise ours.
fn resolved_mode(listed: &[u8], rel_path: &str) -> Option<String> {
    let (mut merged, mut base, mut ours, mut theirs) = (None, None, None, None);
    for info in index_entries(listed, rel_path) {
        let mut fields = info.split(|byte| *byte == b' ');
        let mode = String::from_utf8_lossy(fields.next()?).into_owned();
        match fields.nth(1)? {
            b"1" => base = Some(mode),
            b"2" => ours = Some(mode),
            b"3" => theirs = Some(mode),
            _ => merged = Some(mode),
        }
    }
    if ours == base {
        merged.or(theirs).or(ours)
    } else {
        merged.or(ours).or(theirs)
    }
}

#[cfg(test)]
mod tests;
