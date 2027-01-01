//! Live filesystem watcher for active projects using `notify` (`FSEvents` on macOS).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use notify::event::ModifyKind;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tracing::debug;

mod change_feed;
mod remote;

pub use change_feed::{ChangeFeed, FeedBatch};

use crate::ProjectError;
use crate::skip::{
    is_always_skipped_entry_name, is_atomic_save_temp_name, path_has_always_skipped_component,
};

const MAX_PENDING_PATHS: usize = 4_096;

struct WatchRoots {
    given: PathBuf,
    canonical: Option<PathBuf>,
}

impl WatchRoots {
    fn new(root: &Path) -> Self {
        if creso_ssh::is_remote(root) {
            // Remote watchers report paths in the same remote form as the root.
            return Self {
                given: root.to_path_buf(),
                canonical: None,
            };
        }
        // Watchers report absolute paths, and some backends resolve symlinks in the root.
        let given = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
        let canonical = root.canonicalize().ok().filter(|path| *path != given);
        Self { given, canonical }
    }

    fn relative<'a>(&self, path: &'a Path) -> Option<&'a Path> {
        path.strip_prefix(&self.given).ok().or_else(|| {
            self.canonical
                .as_ref()
                .and_then(|root| path.strip_prefix(root).ok())
        })
    }

    fn is_ignored(&self, path: &Path) -> bool {
        path_has_always_skipped_component(self.relative(path).unwrap_or(path))
    }

    /// The outermost skipped folder `path` is in, unless it belongs to Git or to a save.
    fn skipped_folder<'a>(&self, path: &'a Path) -> Option<&'a Path> {
        let relative = self.relative(path)?;
        let outside = relative
            .components()
            .take_while(|component| !is_always_skipped_entry_name(component.as_os_str()));
        let depth = outside.count();
        let name = relative.components().nth(depth)?.as_os_str();
        if name == ".git" || is_atomic_save_temp_name(name) {
            return None;
        }
        let below = relative.components().count().checked_sub(depth + 1)?;
        path.ancestors().nth(below)
    }
}

/// Coalesced filesystem changes that can affect directory listings.
#[derive(Debug, Default)]
pub struct ExplorerChanges {
    paths: HashSet<PathBuf>,
    rescan: bool,
    quick_open: QuickOpenChanges,
}

/// What changed for the project-wide file list of Quick Open.
#[derive(Debug, Default)]
enum QuickOpenChanges {
    #[default]
    None,
    /// Paths relative to the project root that were created, removed, renamed, or replaced.
    Files(HashSet<PathBuf>),
    /// Ignore rules or more than [`MAX_LISTED_CHANGES`] paths changed.
    Unknown,
}

/// More changed paths than this rebuild the Quick Open list without a closer look.
const MAX_LISTED_CHANGES: usize = 16;

impl QuickOpenChanges {
    fn add(&mut self, relative: Option<&Path>) {
        if matches!(self, Self::None) {
            *self = Self::Files(HashSet::new());
        }
        if let (Self::Files(files), Some(relative)) = (&mut *self, relative)
            && (files.len() < MAX_LISTED_CHANGES || files.contains(relative))
        {
            files.insert(relative.to_path_buf());
        } else {
            *self = Self::Unknown;
        }
    }
}

impl ExplorerChanges {
    /// Whether an event may have changed this directory's listing or replaced the directory.
    pub fn affects_directory(&self, directory: &Path, respect_gitignore: bool) -> bool {
        self.rescan
            || self.paths.iter().any(|path| {
                let parent = path.parent();
                #[cfg(target_os = "linux")]
                if parent.is_some_and(|parent| {
                    parent.parent() == Some(directory)
                        && parent
                            .file_name()
                            .is_some_and(crate::sandbox_placeholders::is_protected_name)
                }) {
                    // Adding or removing a child can change whether a mount point is hidden.
                    return true;
                }
                parent == Some(directory)
                    || directory.starts_with(path)
                    || (respect_gitignore
                        && affects_ignore_rules(path)
                        && parent.is_some_and(|parent| directory.starts_with(parent)))
            })
    }

    /// Whether there is a change that can affect the bounded Quick Open index.
    pub const fn affects_quick_open(&self) -> bool {
        self.rescan || !matches!(self.quick_open, QuickOpenChanges::None)
    }

    /// The changed paths relative to the project root when these are few and no ignore rule
    /// changed. `None` means that any part of the Quick Open index may be outdated.
    pub const fn quick_open_files(&self) -> Option<&HashSet<PathBuf>> {
        match &self.quick_open {
            QuickOpenChanges::Files(files) if !self.rescan => Some(files),
            _ => None,
        }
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

    fn record(&mut self, roots: &WatchRoots, event: &Event) {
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
                if !roots.is_ignored(path) {
                    let relative = roots.relative(path).filter(|_| !affects_ignore_rules(path));
                    self.quick_open.add(relative);
                }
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
    skipped: HashSet<PathBuf>,
}

impl ChangedPaths {
    /// Builds a concrete batch of changed paths (useful in tests and synthetic reloads).
    #[must_use]
    pub fn from_paths(paths: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            paths: paths.into_iter().collect(),
            ..Self::default()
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

    /// Folders like `dist` or `node_modules` in which something changed. They count as unchanged
    /// everywhere else here, but Git may track files in them.
    #[must_use]
    pub const fn skipped_folders(&self) -> &HashSet<PathBuf> {
        &self.skipped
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

    fn record(&mut self, roots: &WatchRoots, event: &Event) {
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
            if roots.is_ignored(path) {
                if let Some(folder) = roots.skipped_folder(path)
                    && !self.skipped.contains(folder)
                    && self.skipped.len() < MAX_PENDING_PATHS
                {
                    self.skipped.insert(folder.to_path_buf());
                }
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
    _backend: Backend,
    dirty: Arc<AtomicBool>,
    explorer_changes: Arc<Mutex<ExplorerChanges>>,
    changed_paths: Arc<Mutex<ChangedPaths>>,
    change_feed: Arc<ChangeFeed>,
}

/// What produces the events: the OS for local projects, the helper for remote ones.
///
/// Held only so dropping the watcher stops the backend.
enum Backend {
    Local { _watcher: RecommendedWatcher },
    Remote { _watch: remote::RemoteWatch },
}

/// Receives every watcher event of one project.
type EventSink = Arc<dyn Fn(Result<Event, notify::Error>) + Send + Sync>;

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
    /// A remote `root` is watched by the helper on its SSH host.
    ///
    /// # Errors
    ///
    /// Returns [`ProjectError::Watcher`] if the OS watcher cannot be initialized, and
    /// [`ProjectError::RemoteWatchUnavailable`] for a remote root whose host is not connected or
    /// has no helper installed.
    pub fn start(root: &Path) -> Result<Self, ProjectError> {
        let dirty = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&dirty);

        let explorer_changes = Arc::new(Mutex::new(ExplorerChanges::default()));
        let pending = Arc::clone(&explorer_changes);
        let changed_paths = Arc::new(Mutex::new(ChangedPaths::default()));
        let pending_paths = Arc::clone(&changed_paths);
        let change_feed = Arc::new(ChangeFeed::default());
        let feed = Arc::clone(&change_feed);
        let roots = WatchRoots::new(root);
        let sink: EventSink = Arc::new(move |event: Result<Event, notify::Error>| {
            let mut changes = pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut file_changes = pending_paths
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Ok(event) = event {
                changes.record(&roots, &event);
                file_changes.record(&roots, &event);
                feed.record(&roots, &event, std::time::SystemTime::now());
                if is_relevant_tree_event(&roots, &event) {
                    debug!(kind = ?event.kind, "Project filesystem change detected");
                    flag.store(true, Ordering::Release);
                }
            } else {
                changes.require_rescan();
                file_changes.require_rescan();
                feed.overflow();
            }
        });

        let backend = if creso_ssh::is_remote(root) {
            Backend::Remote {
                _watch: remote::RemoteWatch::start(root, sink)?,
            }
        } else {
            let mut watcher = notify::recommended_watcher(move |event| sink(event))?;
            watcher.watch(root, RecursiveMode::Recursive)?;
            Backend::Local { _watcher: watcher }
        };

        Ok(Self {
            _backend: backend,
            dirty,
            explorer_changes,
            changed_paths,
            change_feed,
        })
    }

    /// Reports once that anything may have changed, for a consumer that read the project before
    /// this watcher ran.
    pub fn expect_missed_changes(&self) {
        self.explorer_changes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .require_rescan();
        self.changed_paths
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .require_rescan();
        self.dirty.store(true, Ordering::Release);
    }

    /// Timestamped feed of every changed file, independent of the other consumers.
    pub fn change_feed(&self) -> Arc<ChangeFeed> {
        Arc::clone(&self.change_feed)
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

    /// Consumes and resets the dirty flag, returning `true` if changes occurred since the last check.
    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }
}

fn is_relevant_tree_event(roots: &WatchRoots, event: &Event) -> bool {
    let relevant_kind = matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(_)
    );
    if !relevant_kind {
        return false;
    }

    event.paths.iter().any(|path| !roots.is_ignored(path))
}

#[cfg(test)]
mod tests;
