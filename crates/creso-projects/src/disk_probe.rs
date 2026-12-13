//! Cheap mtime/size probes for a small set of open paths (typically out-of-project tabs).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// On-disk identity used to detect external edits without watching whole directory trees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    modified: SystemTime,
    len: u64,
}

/// Tracks `mtime` + length for a bounded set of paths and reports when any of them change.
///
/// Intended for open editor tabs that fall outside the recursive project watcher: a handful of
/// `stat` calls per poll interval, not a second filesystem watch tree.
#[derive(Debug, Default)]
pub struct PathStampProbe {
    stamps: HashMap<PathBuf, Option<FileStamp>>,
}

impl PathStampProbe {
    /// Creates an empty probe with no tracked paths.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the tracked path set.
    ///
    /// New paths seed their stamp from the current metadata (so opening a tab is not a "change").
    /// Paths that leave the set drop their stamps. An unchanged set returns without allocating.
    pub fn set_paths(&mut self, paths: &[PathBuf]) {
        if self.stamps.len() == paths.len() && paths.iter().all(|p| self.stamps.contains_key(p)) {
            return;
        }
        let next: HashSet<&PathBuf> = paths.iter().collect();
        self.stamps.retain(|path, _| next.contains(path));
        for path in next {
            if !self.stamps.contains_key(path) {
                self.stamps.insert(path.clone(), read_stamp(path));
            }
        }
    }

    /// Clears every tracked path (e.g. when the project watcher is torn down).
    pub fn clear(&mut self) {
        self.stamps.clear();
    }

    /// Returns `true` if any tracked path appeared, disappeared, or changed size/mtime.
    ///
    /// Updates stored stamps to the latest metadata so a subsequent poll stays quiet until the
    /// next real change.
    pub fn poll_changed(&mut self) -> bool {
        !self.poll_changed_paths().is_empty()
    }

    /// Like [`Self::poll_changed`], but returns the paths that changed (empty, without
    /// allocating, while nothing did).
    pub fn poll_changed_paths(&mut self) -> Vec<PathBuf> {
        let mut changed = Vec::new();
        for (path, stamp) in &mut self.stamps {
            let current = read_stamp(path);
            if current != *stamp {
                *stamp = current;
                changed.push(path.clone());
            }
        }
        changed
    }
}

/// Returns open file paths that are not under `project_root` (component-wise prefix).
///
/// Without a project root (a window with no project open) every path is outside.
pub fn open_paths_outside_root<'a>(
    project_root: Option<&Path>,
    open_paths: impl IntoIterator<Item = &'a Path>,
) -> Vec<PathBuf> {
    open_paths
        .into_iter()
        .filter(|path| is_outside(project_root, path))
        .map(Path::to_path_buf)
        .collect()
}

/// Returns `true` when the open paths outside `project_root` equal `tracked` (same order).
///
/// Allocation-free, so periodic watcher ticks can skip rebuilding the tracked list when no tab
/// was opened or closed.
pub fn outside_root_paths_match<'a>(
    project_root: Option<&Path>,
    open_paths: impl IntoIterator<Item = &'a Path>,
    tracked: &[PathBuf],
) -> bool {
    open_paths
        .into_iter()
        .filter(|path| is_outside(project_root, path))
        .eq(tracked.iter().map(PathBuf::as_path))
}

fn is_outside(project_root: Option<&Path>, path: &Path) -> bool {
    project_root.is_none_or(|root| !path.starts_with(root))
}

fn read_stamp(path: &Path) -> Option<FileStamp> {
    let meta = fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    Some(FileStamp {
        modified,
        len: meta.len(),
    })
}

#[cfg(test)]
mod tests;
