//! Live filesystem watcher for active projects using `notify` (`FSEvents` on macOS).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use notify::event::ModifyKind;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tracing::debug;

use crate::ProjectError;
use crate::skip::{is_atomic_save_temp_name, path_has_always_skipped_component};

const MAX_PENDING_PATHS: usize = 4_096;

/// Coalesced filesystem changes that can affect directory listings.
#[derive(Debug, Default)]
pub struct ExplorerChanges {
    paths: HashSet<PathBuf>,
    rescan: bool,
}

impl ExplorerChanges {
    /// Whether an event may have changed this directory's listing or replaced the directory.
    pub fn affects_directory(&self, directory: &Path, respect_gitignore: bool) -> bool {
        self.rescan
            || self.paths.iter().any(|path| {
                let parent = path.parent();
                parent == Some(directory)
                    || directory.starts_with(path)
                    || (respect_gitignore
                        && affects_ignore_rules(path)
                        && parent.is_some_and(|parent| directory.starts_with(parent)))
            })
    }

    /// Whether there is a change that can affect the bounded Quick Open index.
    pub fn affects_quick_open(&self) -> bool {
        self.rescan
            || self
                .paths
                .iter()
                .any(|path| !is_ignored_watch_path(path) || path.ends_with(".git/info/exclude"))
    }

    /// Whether the watcher received any changes to directory listings.
    pub fn is_empty(&self) -> bool {
        !self.rescan && self.paths.is_empty()
    }

    /// Whether these changes may have created a `.git` directory in a project that had none.
    ///
    /// `.git` paths are filtered out of the document dirty flag, so `git init` / `git clone`
    /// often arrive only through explorer listing changes. Once a repo is already attached,
    /// this returns `false` — Git constantly writes under `.git`, and rediscovering on every
    /// touch would clear and rebuild the Git UI in a loop.
    pub fn needs_git_rediscovery(&self, has_repo: bool) -> bool {
        if has_repo {
            return false;
        }
        self.rescan
            || self.paths.iter().any(|path| {
                path.components()
                    .any(|component| component.as_os_str() == ".git")
            })
    }

    fn record(&mut self, event: &Event) {
        if self.rescan {
            return;
        }
        if event.need_rescan() || (event.paths.is_empty() && is_listing_event(event.kind)) {
            self.require_rescan();
            return;
        }
        if !matches!(
            event.kind,
            EventKind::Any | EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(_)
        ) {
            return;
        }
        for path in &event.paths {
            if path.ends_with(".git/info/exclude") {
                // Repository-wide ignore rules can affect every descendant.
                self.require_rescan();
                return;
            }
            // Atomic-save siblings must not trigger a listing refresh (would flash in Explorer).
            if path.file_name().is_some_and(is_atomic_save_temp_name) {
                continue;
            }
            if is_listing_event(event.kind) || affects_ignore_rules(path) {
                self.paths.insert(path.clone());
                if self.paths.len() > MAX_PENDING_PATHS {
                    self.require_rescan();
                    return;
                }
            }
        }
    }

    fn require_rescan(&mut self) {
        self.paths.clear();
        self.rescan = true;
    }
}

fn affects_ignore_rules(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name == ".gitignore" || name == ".ignore" || name == ".git")
}

const fn is_listing_event(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::Any
            | EventKind::Create(_)
            | EventKind::Remove(_)
            | EventKind::Modify(ModifyKind::Any | ModifyKind::Name(_) | ModifyKind::Other)
    )
}

/// Coalesced non-ignored file paths reported by the project watcher since the last poll.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ChangedPaths {
    paths: HashSet<PathBuf>,
    rescan: bool,
}

impl ChangedPaths {
    /// Builds a concrete batch of changed paths (useful in tests and synthetic reloads).
    #[must_use]
    pub fn from_paths(paths: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            paths: paths.into_iter().collect(),
            rescan: false,
        }
    }

    /// Whether no relevant file changes were observed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.rescan && self.paths.is_empty()
    }

    /// Whether the watcher overflowed or received an imprecise rescan event and callers must
    /// fall back to a full scan instead of processing individual paths.
    #[must_use]
    pub const fn needs_rescan(&self) -> bool {
        self.rescan
    }

    /// Concrete changed paths collected when [`Self::needs_rescan`] is `false`.
    #[must_use]
    pub const fn paths(&self) -> &HashSet<PathBuf> {
        &self.paths
    }

    /// Returns `true` if `path` (or any ancestor directory) was touched, or if a rescan is needed.
    #[must_use]
    pub fn affects_path(&self, path: &Path) -> bool {
        self.rescan
            || self.paths.contains(path)
            || self
                .paths
                .iter()
                .any(|changed| path.starts_with(changed) || changed.starts_with(path))
    }

    /// Consumes the batch into a sorted-free `Vec<PathBuf>`, or `None` when a full rescan is
    /// required.
    #[must_use]
    pub fn into_paths(self) -> Option<Vec<PathBuf>> {
        if self.rescan {
            None
        } else {
            Some(self.paths.into_iter().collect())
        }
    }

    fn record(&mut self, event: &Event) {
        if self.rescan {
            return;
        }
        if event.need_rescan() {
            self.require_rescan();
            return;
        }
        let relevant_kind = matches!(
            event.kind,
            EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(_)
        );
        if !relevant_kind {
            return;
        }
        if event.paths.is_empty() {
            self.require_rescan();
            return;
        }
        for path in &event.paths {
            if is_ignored_watch_path(path) {
                continue;
            }
            if affects_ignore_rules(path) {
                self.require_rescan();
                return;
            }
            self.paths.insert(path.clone());
            if self.paths.len() > MAX_PENDING_PATHS {
                self.require_rescan();
                return;
            }
        }
    }

    fn require_rescan(&mut self) {
        self.paths.clear();
        self.rescan = true;
    }
}

/// Watches a project directory tree and flips an atomic dirty flag when relevant files change.
///
/// Using an atomic flag coalesces bursts of events (e.g. `cargo build` or `npm install`)
/// so the UI refreshes cleanly without queueing thousands of redundant rescans.
pub struct ProjectWatcher {
    _watcher: RecommendedWatcher,
    dirty: Arc<AtomicBool>,
    explorer_changes: Arc<Mutex<ExplorerChanges>>,
    changed_paths: Arc<Mutex<ChangedPaths>>,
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

        let explorer_changes = Arc::new(Mutex::new(ExplorerChanges::default()));
        let pending = Arc::clone(&explorer_changes);
        let changed_paths = Arc::new(Mutex::new(ChangedPaths::default()));
        let pending_paths = Arc::clone(&changed_paths);
        let mut watcher =
            notify::recommended_watcher(move |event: Result<Event, notify::Error>| {
                let mut changes = pending
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let mut file_changes = pending_paths
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Ok(event) = event {
                    changes.record(&event);
                    file_changes.record(&event);
                    if is_relevant_tree_event(&event) {
                        debug!(kind = ?event.kind, "Project filesystem change detected");
                        flag.store(true, Ordering::Release);
                    }
                } else {
                    changes.require_rescan();
                    file_changes.require_rescan();
                }
            })?;

        watcher.watch(root, RecursiveMode::Recursive)?;

        Ok(Self {
            _watcher: watcher,
            dirty,
            explorer_changes,
            changed_paths,
        })
    }

    /// Takes the accumulated changes to the Explorer's directory listings.
    pub fn take_explorer_changes(&self) -> ExplorerChanges {
        let mut pending = self
            .explorer_changes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::take(&mut *pending)
    }

    /// Takes the accumulated non-ignored file paths changed since the last poll.
    pub fn take_changed_paths(&self) -> ChangedPaths {
        let mut pending = self
            .changed_paths
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::take(&mut *pending)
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
    path_has_always_skipped_component(path)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use notify::event::{CreateKind, DataChange, EventAttributes, Flag, ModifyKind, RenameMode};
    use notify::{Event, EventKind};

    use super::{ExplorerChanges, is_ignored_watch_path, is_relevant_tree_event};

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
    fn atomic_save_temps_do_not_dirty_explorer_listings() {
        let mut changes = ExplorerChanges::default();
        changes.record(
            &Event::new(EventKind::Create(CreateKind::File))
                .add_path(PathBuf::from("/repo/src/.main.rs.creso-tmp-1234-999")),
        );
        assert!(changes.is_empty());
        assert!(!changes.affects_directory(Path::new("/repo/src"), false));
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

    #[test]
    fn invalidates_both_rename_parents_and_any_cached_descendants() {
        let mut changes = ExplorerChanges::default();
        changes.record(
            &Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)))
                .add_path(PathBuf::from("/repo/old/folder"))
                .add_path(PathBuf::from("/repo/new/folder")),
        );
        assert!(changes.affects_directory(Path::new("/repo/old"), true));
        assert!(changes.affects_directory(Path::new("/repo/new"), true));
        assert!(changes.affects_directory(Path::new("/repo/old/folder/sub"), true));
        assert!(!changes.affects_directory(Path::new("/repo"), true));
        assert!(!changes.affects_directory(Path::new("/repo/other"), true));
        assert!(changes.affects_quick_open());
    }

    #[test]
    fn tracks_build_root_changes_for_the_explorer() {
        let mut changes = ExplorerChanges::default();
        changes.record(
            &Event::new(EventKind::Create(CreateKind::File))
                .add_path(PathBuf::from("/repo/target/debug/new")),
        );
        assert!(changes.affects_directory(Path::new("/repo/target/debug"), false));
        assert!(!changes.affects_directory(Path::new("/repo/target"), false));
        assert!(!changes.affects_quick_open());
    }

    #[test]
    fn regular_writes_keep_listings_but_ignore_rule_writes_invalidate_descendants() {
        let mut changes = ExplorerChanges::default();
        let write = EventKind::Modify(ModifyKind::Data(DataChange::Content));
        changes.record(&Event::new(write).add_path(PathBuf::from("/repo/src/main.rs")));
        assert!(changes.is_empty());

        changes.record(&Event::new(write).add_path(PathBuf::from("/repo/src/.gitignore")));
        assert!(changes.affects_directory(Path::new("/repo/src/nested"), true));
        assert!(!changes.affects_directory(Path::new("/repo/src/nested"), false));
        assert!(!changes.affects_directory(Path::new("/repo/lib"), true));
        assert!(changes.affects_quick_open());
    }

    #[test]
    fn dropped_events_request_a_full_refresh() {
        let mut changes = ExplorerChanges::default();
        changes.record(&Event::new(EventKind::Other).set_flag(Flag::Rescan));
        assert!(changes.affects_directory(Path::new("/repo/any"), true));
        assert!(changes.affects_quick_open());
    }

    #[test]
    fn git_directory_create_requests_rediscovery_only_without_repo() {
        let mut changes = ExplorerChanges::default();
        changes.record(
            &Event::new(EventKind::Create(CreateKind::Folder))
                .add_path(PathBuf::from("/repo/.git")),
        );
        assert!(changes.needs_git_rediscovery(false));
        // Existing repos must not rediscover — Git writes under `.git` continuously.
        assert!(!changes.needs_git_rediscovery(true));
    }

    #[test]
    fn nested_git_path_requests_rediscovery_only_without_repo() {
        let mut changes = ExplorerChanges::default();
        changes.record(
            &Event::new(EventKind::Create(CreateKind::File))
                .add_path(PathBuf::from("/repo/.git/HEAD")),
        );
        assert!(changes.needs_git_rediscovery(false));
        assert!(!changes.needs_git_rediscovery(true));
    }

    #[test]
    fn ordinary_file_changes_do_not_request_rediscovery() {
        let mut changes = ExplorerChanges::default();
        changes.record(
            &Event::new(EventKind::Create(CreateKind::File))
                .add_path(PathBuf::from("/repo/src/main.rs")),
        );
        assert!(!changes.needs_git_rediscovery(true));
        assert!(!changes.needs_git_rediscovery(false));
    }

    #[test]
    fn rescan_without_repo_requests_rediscovery() {
        let mut changes = ExplorerChanges::default();
        changes.record(&Event::new(EventKind::Other).set_flag(Flag::Rescan));
        assert!(changes.needs_git_rediscovery(false));
        assert!(!changes.needs_git_rediscovery(true));
    }

    #[test]
    fn changed_paths_tracks_concrete_files_and_filters_ignored_paths() {
        let mut changes = super::ChangedPaths::default();
        changes.record(
            &Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)))
                .add_path(PathBuf::from("/repo/src/main.rs")),
        );
        changes.record(
            &Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)))
                .add_path(PathBuf::from("/repo/target/debug/cresoedit")),
        );
        changes.record(
            &Event::new(EventKind::Create(CreateKind::File))
                .add_path(PathBuf::from("/repo/src/.main.rs.creso-tmp-1-2")),
        );
        assert!(!changes.is_empty());
        assert!(!changes.needs_rescan());
        assert!(changes.affects_path(Path::new("/repo/src/main.rs")));
        assert!(!changes.affects_path(Path::new("/repo/src/other.rs")));
        assert_eq!(changes.paths().len(), 1);
    }

    #[test]
    fn changed_paths_escalates_to_rescan_on_gitignore_or_rescan_flag() {
        let mut ignore_change = super::ChangedPaths::default();
        ignore_change.record(
            &Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)))
                .add_path(PathBuf::from("/repo/.gitignore")),
        );
        assert!(ignore_change.needs_rescan());
        assert!(ignore_change.affects_path(Path::new("/repo/any/file.rs")));
        assert!(ignore_change.into_paths().is_none());

        let mut rescan_flag = super::ChangedPaths::default();
        rescan_flag.record(&Event::new(EventKind::Other).set_flag(Flag::Rescan));
        assert!(rescan_flag.needs_rescan());
    }
}
