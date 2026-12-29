//! Making sure a session's working folder exists before its CLI starts.
//!
//! A chat remembers the folder it ran in. Features that run chats in temporary folders (Creso
//! Pilot worktrees) remove them afterwards, so continuing such a chat would start the CLI in a
//! missing folder (`No such file or directory`). The launcher passes a [`CwdRestore`] that
//! recreates the folder; without one, the user gets a readable error.

use std::fmt;
use std::path::Path;
use std::sync::Arc;

type RestoreFn = dyn Fn(&Path) -> Result<(), String> + Send + Sync;

/// Recreates a session's missing working folder. Runs on the session's background thread.
#[derive(Clone)]
pub struct CwdRestore(Arc<RestoreFn>);

impl CwdRestore {
    /// Wraps `restore`, which gets the missing folder and recreates it.
    pub fn new(restore: impl Fn(&Path) -> Result<(), String> + Send + Sync + 'static) -> Self {
        Self(Arc::new(restore))
    }

    /// Recreates `folder`. Blocks.
    ///
    /// # Errors
    /// Returns why the folder could not be recreated, in the words of the user.
    pub fn run(&self, folder: &Path) -> Result<(), String> {
        (self.0)(folder)
    }
}

impl fmt::Debug for CwdRestore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CwdRestore")
    }
}

/// Ensures `cwd` is a folder, recreating it with `restore` when it is missing.
///
/// Returns the message to show in the chat when the folder is missing and cannot be restored.
pub(super) fn ensure_cwd(cwd: &Path, restore: Option<&CwdRestore>) -> Result<(), String> {
    // A folder on an SSH host is checked there when the agent starts in it.
    if creso_ssh::is_remote(cwd) || cwd.is_dir() {
        return Ok(());
    }
    let Some(restore) = restore else {
        return Err(format!(
            "The folder this chat runs in no longer exists: {}",
            cwd.display()
        ));
    };
    restore.run(cwd).map_err(|err| {
        format!(
            "The folder this chat ran in was removed and could not be recreated ({}): {err}",
            cwd.display()
        )
    })?;
    if cwd.is_dir() {
        Ok(())
    } else {
        Err(format!(
            "The folder this chat ran in was removed and could not be recreated: {}",
            cwd.display()
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{CwdRestore, ensure_cwd};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn existing_folder_never_calls_restore() -> TestResult {
        let dir = tempfile::tempdir()?;
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let restore = CwdRestore::new(move |_| {
            counter.fetch_add(1, Ordering::Relaxed);
            Ok(())
        });
        assert_eq!(ensure_cwd(dir.path(), Some(&restore)), Ok(()));
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        Ok(())
    }

    #[test]
    fn missing_folder_without_restore_explains_why() -> TestResult {
        let dir = tempfile::tempdir()?;
        let gone = dir.path().join("issue-80");
        let err = ensure_cwd(&gone, None).err().unwrap_or_default();
        assert!(err.contains("no longer exists"), "{err}");
        assert!(err.contains("issue-80"), "{err}");
        Ok(())
    }

    #[test]
    fn missing_folder_is_recreated() -> TestResult {
        let dir = tempfile::tempdir()?;
        let gone = dir.path().join("worktrees").join("issue-80");
        let restore =
            CwdRestore::new(|path| std::fs::create_dir_all(path).map_err(|e| e.to_string()));
        assert_eq!(ensure_cwd(&gone, Some(&restore)), Ok(()));
        assert!(gone.is_dir());
        Ok(())
    }

    #[test]
    fn failed_restore_reports_the_reason() -> TestResult {
        let dir = tempfile::tempdir()?;
        let gone = dir.path().join("issue-80");
        let failing = CwdRestore::new(|_| Err(String::from("no base branch")));
        let err = ensure_cwd(&gone, Some(&failing)).err().unwrap_or_default();
        assert!(err.contains("no base branch"), "{err}");
        let silent = CwdRestore::new(|_| Ok(()));
        let err = ensure_cwd(&gone, Some(&silent)).err().unwrap_or_default();
        assert!(err.contains("could not be recreated"), "{err}");
        Ok(())
    }
}
