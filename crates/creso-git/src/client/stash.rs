use super::GitRepo;
use crate::{GitError, GitErrorCode, StashEntry, StashOptions};

impl GitRepo {
    /// Stashes current working-tree and staged changes (including untracked files).
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git stash push` fails.
    pub fn stash_push(&self, message: Option<&str>) -> Result<(), GitError> {
        self.stash_push_with(&StashOptions {
            message: message.map(str::to_owned),
            include_untracked: true,
            staged_only: false,
        })
    }

    /// Stashes changes using explicit [`StashOptions`].
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git stash push` fails.
    pub fn stash_push_with(&self, options: &StashOptions) -> Result<(), GitError> {
        let mut args: Vec<&str> = vec!["stash", "push"];
        if options.staged_only {
            args.push("-S");
        } else if options.include_untracked {
            args.push("-u");
        }
        if let Some(msg) = options
            .message
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
        {
            args.push("-m");
            args.push(msg);
        }
        self.run_git(&args)?;
        Ok(())
    }

    /// Drops all saved stashes (`git stash clear`).
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git stash clear` fails.
    pub fn stash_drop_all(&self) -> Result<(), GitError> {
        self.run_git(&["stash", "clear"])?;
        Ok(())
    }

    /// Pops the latest stash entry back onto the working tree.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git stash pop` fails.
    pub fn stash_pop(&self) -> Result<(), GitError> {
        self.run_git(&["stash", "pop"])?;
        Ok(())
    }

    /// Lists stash entries (`stash@{n}` newest first).
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git stash list` fails.
    pub fn stash_list(&self) -> Result<Vec<StashEntry>, GitError> {
        let stdout = self.run_git(&["stash", "list", "--pretty=format:%gd%x09%H%x09%s"])?;
        let text = String::from_utf8_lossy(&stdout);
        let mut entries = Vec::new();
        for line in text.lines() {
            let mut parts = line.splitn(3, '\t');
            let (Some(ref_part), Some(oid), Some(message)) =
                (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            // ref_part looks like `stash@{0}`
            let Ok(index) = ref_part
                .trim_start_matches("stash@{")
                .trim_end_matches('}')
                .parse::<u32>()
            else {
                continue;
            };
            entries.push(StashEntry {
                index,
                oid: oid.to_owned(),
                message: message.to_owned(),
            });
        }
        Ok(entries)
    }

    /// Applies `stash@{index}` without dropping it.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if apply fails.
    pub fn stash_apply(&self, index: u32) -> Result<(), GitError> {
        let spec = format!("stash@{{{index}}}");
        self.run_git(&["stash", "apply", &spec])?;
        Ok(())
    }

    /// Drops `stash@{index}`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if drop fails.
    pub fn stash_drop(&self, index: u32) -> Result<(), GitError> {
        let spec = format!("stash@{{{index}}}");
        self.run_git(&["stash", "drop", &spec])?;
        Ok(())
    }
    /// Drops the stash only if the confirmed object still occupies its original slot.
    ///
    /// # Errors
    ///
    /// Returns an error if the stash list changed or Git cannot drop the entry.
    pub fn stash_drop_confirmed(&self, entry: &StashEntry) -> Result<(), GitError> {
        if !self
            .stash_list()?
            .iter()
            .any(|current| current.index == entry.index && current.oid == entry.oid)
        {
            return Err(GitError::custom(
                "stash drop",
                "The stash list changed. Review the entry and try again.",
                GitErrorCode::Unknown,
            ));
        }
        self.stash_drop(entry.index)
    }
}
