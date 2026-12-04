//! Off-thread mtime/size probing for open tabs that live outside the project tree.
//!
//! The recursive project watcher does not cover those tabs, so the watcher tick probes them.
//! `stat` can block for seconds on network mounts, iCloud, or sleeping drives, so the UI thread
//! only syncs the tracked path list (allocation-free while tabs are unchanged) and hands a
//! [`ProbeJob`] to the background executor.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use creso_projects::{PathStampProbe, open_paths_outside_root, outside_root_paths_match};

/// UI-owned tracking state; the stamp probe itself is only locked by background jobs.
#[derive(Debug, Default)]
pub(super) struct ExternalOpenProbe {
    paths: Arc<[PathBuf]>,
    probe: Arc<Mutex<PathStampProbe>>,
}

/// One background poll over the currently tracked out-of-project paths.
#[derive(Debug)]
pub(super) struct ProbeJob {
    paths: Arc<[PathBuf]>,
    probe: Arc<Mutex<PathStampProbe>>,
}

impl ExternalOpenProbe {
    /// Drops every tracked path and stamp (e.g. when the project watcher is replaced).
    ///
    /// A job still running on the old probe finishes harmlessly against its own copy.
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    /// Syncs the tracked paths with the open tabs and returns a job when any need probing.
    pub(super) fn prepare<'a, I>(&mut self, root: Option<&Path>, open_paths: I) -> Option<ProbeJob>
    where
        I: IntoIterator<Item = &'a Path> + Clone,
    {
        let Some(root) = root else {
            if !self.paths.is_empty() {
                self.reset();
            }
            return None;
        };
        if !outside_root_paths_match(root, open_paths.clone(), &self.paths) {
            self.paths = open_paths_outside_root(root, open_paths).into();
        }
        if self.paths.is_empty() {
            // Fresh stamps next time a tab outside the root opens, so it is not a "change".
            self.probe = Arc::default();
            return None;
        }
        Some(ProbeJob {
            paths: Arc::clone(&self.paths),
            probe: Arc::clone(&self.probe),
        })
    }
}

impl ProbeJob {
    /// Blocking: stats every tracked path. Returns `true` if any changed since the last poll.
    pub(super) fn run(self) -> bool {
        let mut probe = self.probe.lock().unwrap_or_else(PoisonError::into_inner);
        probe.set_paths(&self.paths);
        probe.poll_changed()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::time::Duration;

    use super::ExternalOpenProbe;

    #[test]
    fn no_job_without_root_or_outside_tabs() {
        let mut probe = ExternalOpenProbe::default();
        assert!(probe.prepare(None, [Path::new("/x/a.rs")]).is_none());
        let root = Some(Path::new("/p"));
        assert!(probe.prepare(root, [Path::new("/p/a.rs")]).is_none());
    }

    #[test]
    fn detects_external_edit_through_background_jobs() -> Result<(), Box<dyn std::error::Error>> {
        let project = tempfile::tempdir()?;
        let outside = tempfile::tempdir()?;
        let file = outside.path().join("notes.txt");
        fs::write(&file, "one")?;

        let mut probe = ExternalOpenProbe::default();
        let open = [file.as_path()];
        let job = probe
            .prepare(Some(project.path()), open)
            .ok_or("expected a job")?;
        assert!(!job.run(), "opening a tab is not a change");

        std::thread::sleep(Duration::from_millis(20));
        fs::write(&file, "two")?;
        let job = probe
            .prepare(Some(project.path()), open)
            .ok_or("expected a job")?;
        assert!(job.run());
        let job = probe
            .prepare(Some(project.path()), open)
            .ok_or("expected a job")?;
        assert!(!job.run());
        Ok(())
    }

    #[test]
    fn closing_the_last_outside_tab_forgets_stamps() -> Result<(), Box<dyn std::error::Error>> {
        let project = tempfile::tempdir()?;
        let outside = tempfile::tempdir()?;
        let file = outside.path().join("notes.txt");
        fs::write(&file, "one")?;

        let mut probe = ExternalOpenProbe::default();
        let job = probe
            .prepare(Some(project.path()), [file.as_path()])
            .ok_or("expected a job")?;
        assert!(!job.run());
        assert!(probe.prepare(Some(project.path()), []).is_none());

        std::thread::sleep(Duration::from_millis(20));
        fs::write(&file, "edited while closed")?;
        // Reopening seeds a fresh stamp instead of reporting the edit made while it was closed.
        let job = probe
            .prepare(Some(project.path()), [file.as_path()])
            .ok_or("expected a job")?;
        assert!(!job.run());
        Ok(())
    }
}
