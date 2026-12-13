//! Off-thread mtime/size probing for open tabs that live outside the project tree.
//!
//! The recursive project watcher does not cover those tabs, so the watcher tick probes them. A
//! window without a project probes every tab with a path (`projectless_probe`).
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
    ///
    /// Without a project `root` every tab with a path is probed.
    pub(super) fn prepare<'a, I>(&mut self, root: Option<&Path>, open_paths: I) -> Option<ProbeJob>
    where
        I: IntoIterator<Item = &'a Path> + Clone,
    {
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
    /// Blocking: stats every tracked path. Returns those that changed since the last poll.
    pub(super) fn run(self) -> Vec<PathBuf> {
        let mut probe = self.probe.lock().unwrap_or_else(PoisonError::into_inner);
        probe.set_paths(&self.paths);
        probe.poll_changed_paths()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use super::ExternalOpenProbe;

    #[test]
    fn no_job_without_tabs_outside_the_root() {
        let mut probe = ExternalOpenProbe::default();
        let root = Some(Path::new("/p"));
        assert!(probe.prepare(root, [Path::new("/p/a.rs")]).is_none());
        assert!(probe.prepare(None, []).is_none());
    }

    #[test]
    fn without_a_project_every_tab_is_probed() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("a.txt");
        fs::write(&file, "one")?;

        let mut probe = ExternalOpenProbe::default();
        let open = [file.as_path()];
        let job = probe.prepare(None, open).ok_or("expected a job")?;
        assert_eq!(
            job.run(),
            Vec::<PathBuf>::new(),
            "opening a tab is not a change"
        );

        std::thread::sleep(Duration::from_millis(20));
        fs::write(&file, "one\nappended by another program\n")?;
        let job = probe.prepare(None, open).ok_or("expected a job")?;
        assert_eq!(job.run(), vec![file.clone()]);
        Ok(())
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
        assert_eq!(
            job.run(),
            Vec::<PathBuf>::new(),
            "opening a tab is not a change"
        );

        std::thread::sleep(Duration::from_millis(20));
        fs::write(&file, "two")?;
        let job = probe
            .prepare(Some(project.path()), open)
            .ok_or("expected a job")?;
        assert_eq!(job.run(), vec![file.clone()]);
        let job = probe
            .prepare(Some(project.path()), open)
            .ok_or("expected a job")?;
        assert_eq!(job.run(), Vec::<PathBuf>::new());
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
        assert_eq!(job.run(), Vec::<PathBuf>::new());
        assert!(probe.prepare(Some(project.path()), []).is_none());

        std::thread::sleep(Duration::from_millis(20));
        fs::write(&file, "edited while closed")?;
        // Reopening seeds a fresh stamp instead of reporting the edit made while it was closed.
        let job = probe
            .prepare(Some(project.path()), [file.as_path()])
            .ok_or("expected a job")?;
        assert_eq!(job.run(), Vec::<PathBuf>::new());
        Ok(())
    }
}
