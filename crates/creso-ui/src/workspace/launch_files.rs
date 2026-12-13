//! Files a launch (`cresoedit <files>`, see [`crate::launch`]) opens in a window that is still
//! restoring its last session.
//!
//! A restored window opens its project in the background, and opening a project replaces the
//! window's tabs with the project's saved ones. Files a launch opened before that would vanish,
//! so they wait until the saved tabs are open and then open on top of them.

use std::path::PathBuf;

use super::session::RestoredTabs;

/// The last session of a window while it opens: its tabs, and the launch files that wait for
/// them.
#[derive(Debug, Default)]
pub(super) struct PendingRestore {
    /// The tabs of the last session while they are still opening.
    pub(super) tabs: RestoredTabs,
    pub(super) launch_files: LaunchFiles,
}

impl PendingRestore {
    /// The last session of a new window; `restoring` while it still opens a saved session.
    pub(super) const fn new(tabs: RestoredTabs, restoring: bool) -> Self {
        Self {
            tabs,
            launch_files: LaunchFiles::new(restoring),
        }
    }

    /// Whether the window still restores its last session.
    pub(super) const fn is_restoring(&self) -> bool {
        self.launch_files.restoring
    }
}

/// The launch files of a window while it restores its last session.
#[derive(Debug, Default)]
pub(super) struct LaunchFiles {
    /// Whether the window still restores its last session.
    restoring: bool,
    /// The files that wait for the restore, in launch order.
    waiting: Vec<PathBuf>,
}

impl LaunchFiles {
    /// The launch files of a new window; `restoring` when it opens a saved session.
    const fn new(restoring: bool) -> Self {
        Self {
            restoring,
            waiting: Vec::new(),
        }
    }

    /// Hands over the `files` of a launch. They come back to open now, or wait (`None`) while
    /// the window restores. A file asked for again moves to the end: it comes to the front.
    pub(super) fn offer(&mut self, files: Vec<PathBuf>) -> Option<Vec<PathBuf>> {
        if !self.restoring {
            return Some(files);
        }
        for file in files {
            self.waiting.retain(|waiting| *waiting != file);
            self.waiting.push(file);
        }
        None
    }

    /// Ends the restore and returns the files that waited for it.
    pub(super) fn finish(&mut self) -> Vec<PathBuf> {
        self.restoring = false;
        std::mem::take(&mut self.waiting)
    }
}

/// The tabs for the files of a launch: the last one comes to the front.
pub(super) fn launch_tabs(files: Vec<PathBuf>) -> RestoredTabs {
    let active = files.last().cloned();
    RestoredTabs::plain(files, active)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{LaunchFiles, launch_tabs};

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_window_that_restores_nothing_opens_launch_files_at_once() {
        let mut files = LaunchFiles::new(false);
        assert_eq!(
            files.offer(paths(&["/p/c.txt"])),
            Some(paths(&["/p/c.txt"]))
        );
        assert_eq!(files.finish(), Vec::<PathBuf>::new());
    }

    #[test]
    fn launch_files_wait_for_the_restore_and_open_after_it() {
        let mut files = LaunchFiles::new(true);
        assert_eq!(files.offer(paths(&["/p/c.txt", "/p/orange.png"])), None);
        assert_eq!(files.offer(paths(&["/p/doc.pdf"])), None);
        assert_eq!(
            files.finish(),
            paths(&["/p/c.txt", "/p/orange.png", "/p/doc.pdf"])
        );
        // Later launches open at once, and the restore ends only once.
        assert_eq!(
            files.offer(paths(&["/p/d.txt"])),
            Some(paths(&["/p/d.txt"]))
        );
        assert_eq!(files.finish(), Vec::<PathBuf>::new());
    }

    #[test]
    fn a_file_asked_for_again_moves_to_the_end() {
        let mut files = LaunchFiles::new(true);
        assert_eq!(files.offer(paths(&["/p/a.txt", "/p/b.txt"])), None);
        assert_eq!(files.offer(paths(&["/p/a.txt"])), None);
        assert_eq!(files.finish(), paths(&["/p/b.txt", "/p/a.txt"]));
    }

    #[test]
    fn the_last_launch_file_comes_to_the_front() {
        let tabs = launch_tabs(paths(&["/p/c.txt", "/p/orange.png"]));
        assert_eq!(tabs.files, paths(&["/p/c.txt", "/p/orange.png"]));
        assert_eq!(tabs.active, Some(PathBuf::from("/p/orange.png")));
        assert!(tabs.editor.is_empty());
    }
}
