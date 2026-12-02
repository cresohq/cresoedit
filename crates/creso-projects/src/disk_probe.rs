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
    /// Paths that leave the set drop their stamps.
    pub fn set_paths(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        let next: HashSet<PathBuf> = paths.into_iter().collect();
        self.stamps.retain(|path, _| next.contains(path));
        for path in next {
            self.stamps
                .entry(path.clone())
                .or_insert_with(|| read_stamp(&path));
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
        let mut changed = false;
        for (path, stamp) in &mut self.stamps {
            let current = read_stamp(path);
            if current != *stamp {
                *stamp = current;
                changed = true;
            }
        }
        changed
    }
}

/// Returns open file paths that are not under `project_root` (component-wise prefix).
pub fn open_paths_outside_root<'a>(
    project_root: &Path,
    open_paths: impl IntoIterator<Item = &'a Path>,
) -> Vec<PathBuf> {
    open_paths
        .into_iter()
        .filter(|path| !path.starts_with(project_root))
        .map(Path::to_path_buf)
        .collect()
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
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::{PathStampProbe, open_paths_outside_root};

    fn temp_dir(label: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("creso-disk-probe-{label}-{nonce}"));
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    #[test]
    fn outside_root_filters_project_paths() {
        let root = Path::new("/Users/me/project");
        let open = [
            Path::new("/Users/me/project/src/main.rs"),
            Path::new("/Users/me/other/notes.txt"),
            Path::new("/Users/me/project-backup/main.rs"),
            Path::new("/tmp/scratch.rs"),
        ];
        let outside = open_paths_outside_root(root, open);
        assert_eq!(
            outside,
            vec![
                PathBuf::from("/Users/me/other/notes.txt"),
                PathBuf::from("/Users/me/project-backup/main.rs"),
                PathBuf::from("/tmp/scratch.rs"),
            ]
        );
    }

    #[test]
    fn opening_a_path_does_not_count_as_change() -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_dir("open")?;
        let file = dir.join("a.txt");
        fs::write(&file, "one")?;

        let mut probe = PathStampProbe::new();
        probe.set_paths([file]);
        assert!(!probe.poll_changed());

        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn content_rewrite_is_detected() -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_dir("rewrite")?;
        let file = dir.join("a.txt");
        fs::write(&file, "one")?;

        let mut probe = PathStampProbe::new();
        probe.set_paths([file.clone()]);
        assert!(!probe.poll_changed());

        // Ensure mtime can move forward on coarse filesystems.
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&file, "two")?;
        assert!(probe.poll_changed());
        assert!(!probe.poll_changed());

        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn deletion_and_recreate_are_detected() -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_dir("delete")?;
        let file = dir.join("a.txt");
        fs::write(&file, "one")?;

        let mut probe = PathStampProbe::new();
        probe.set_paths([file.clone()]);
        assert!(!probe.poll_changed());

        fs::remove_file(&file)?;
        assert!(probe.poll_changed());
        assert!(!probe.poll_changed());

        std::thread::sleep(Duration::from_millis(20));
        fs::write(&file, "again")?;
        assert!(probe.poll_changed());

        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn dropped_paths_stop_being_polled() -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_dir("drop")?;
        let file = dir.join("a.txt");
        fs::write(&file, "one")?;

        let mut probe = PathStampProbe::new();
        probe.set_paths([file.clone()]);
        probe.set_paths(Vec::<PathBuf>::new());
        probe.clear();

        std::thread::sleep(Duration::from_millis(20));
        fs::write(&file, "two")?;
        // No tracked paths → quiet even if the file changed on disk.
        assert!(!probe.poll_changed());

        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
