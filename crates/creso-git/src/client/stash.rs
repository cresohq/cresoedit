use super::GitRepo;
use crate::{GitError, StashEntry};

impl GitRepo {
    /// Stashes current working-tree and staged changes.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git stash push` fails.
    pub fn stash_push(&self, message: Option<&str>) -> Result<(), GitError> {
        if let Some(msg) = message.filter(|m| !m.trim().is_empty()) {
            self.run_git(&["stash", "push", "-u", "-m", msg])?;
        } else {
            self.run_git(&["stash", "push", "-u"])?;
        }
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
            return Err(GitError::CommandFailed {
                subcommand: "stash drop".to_owned(),
                stderr: "The stash list changed. Review the entry and try again.".to_owned(),
            });
        }
        self.stash_drop(entry.index)
    }
}
