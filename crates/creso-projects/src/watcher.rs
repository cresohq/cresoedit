//! Live filesystem watcher for active projects using `notify` (`FSEvents` on macOS).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tracing::debug;

use crate::ProjectError;

/// Watches a project directory tree and flips an atomic dirty flag when relevant files change.
///
/// Using an atomic flag coalesces bursts of events (e.g. `cargo build` or `npm install`)
/// so the UI refreshes cleanly without queueing thousands of redundant rescans.
pub struct ProjectWatcher {
    _watcher: RecommendedWatcher,
    dirty: Arc<AtomicBool>,
}

impl std::fmt::Debug for ProjectWatcher {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProjectWatcher")
            .field("dirty", &self.dirty.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl ProjectWatcher {
    /// Starts recursively watching `root` for file creation, removal, or rename events.
    ///
    /// # Errors
    ///
    /// Returns [`ProjectError::Watcher`] if the OS watcher cannot be initialized.
    pub fn start(root: &Path) -> Result<Self, ProjectError> {
        let dirty = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&dirty);

        let mut watcher =
            notify::recommended_watcher(move |event: Result<Event, notify::Error>| {
                if let Ok(event) = event
                    && is_relevant_tree_event(&event)
                {
                    debug!(kind = ?event.kind, "Project filesystem change detected");
                    flag.store(true, Ordering::Release);
                }
            })?;

        watcher.watch(root, RecursiveMode::Recursive)?;

        Ok(Self {
            _watcher: watcher,
            dirty,
        })
    }

    /// Returns a shareable handle that flips to `true` whenever a relevant change occurs.
    pub fn dirty_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.dirty)
    }

    /// Consumes and resets the dirty flag, returning `true` if changes occurred since the last check.
    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }
}

fn is_relevant_tree_event(event: &Event) -> bool {
    let relevant_kind = matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(_)
    );
    if !relevant_kind {
        return false;
    }

    event.paths.iter().any(|path| !is_ignored_watch_path(path))
}

fn is_ignored_watch_path(path: &Path) -> bool {
    path.components().any(|component| {
        let text = component.as_os_str();
        text == ".git"
            || text == "target"
            || text == "node_modules"
            || text == ".DS_Store"
            || text.to_string_lossy().contains(".creso-tmp-")
    })
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use notify::event::{CreateKind, EventAttributes, ModifyKind};
    use notify::{Event, EventKind};

    use super::{is_ignored_watch_path, is_relevant_tree_event};

    #[test]
    fn filters_noisy_build_and_git_paths() {
        assert!(is_ignored_watch_path(Path::new("/repo/.git/index.lock")));
        assert!(is_ignored_watch_path(Path::new("/repo/target/debug/app")));
        assert!(is_ignored_watch_path(Path::new(
            "/repo/node_modules/pkg/a.js"
        )));
        assert!(is_ignored_watch_path(Path::new(
            "/repo/src/.main.rs.creso-tmp-1234-999"
        )));
        assert!(!is_ignored_watch_path(Path::new("/repo/src/main.rs")));
    }

    #[test]
    fn marks_regular_file_modifications_as_relevant() {
        let event = Event {
            kind: EventKind::Modify(ModifyKind::Data(notify::event::DataChange::Any)),
            paths: vec![PathBuf::from("/repo/src/main.rs")],
            attrs: EventAttributes::default(),
        };
        assert!(is_relevant_tree_event(&event));
    }

    #[test]
    fn ignores_only_noop_or_ignored_path_events() {
        let event = Event {
            kind: EventKind::Create(CreateKind::File),
            paths: vec![PathBuf::from("/repo/target/debug/app")],
            attrs: EventAttributes::default(),
        };
        assert!(!is_relevant_tree_event(&event));
    }
}
