//! The project-wide file list of Quick Open, rebuilt in the background when it may be outdated.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use creso_kit::Context;
use creso_projects::{
    DEFAULT_MAX_INDEX_ENTRIES, ExplorerChanges, ProjectFile, lists_all_files, scan_project_files,
};

use super::{CresoWorkspace, ExplorerWorkspaceState};

/// How long [`UnlistedFiles`] counts. Git can start to track a file without a notice here.
const UNLISTED_FOR: Duration = Duration::from_secs(30);

/// More of them than this are forgotten at the next scan.
const MAX_UNLISTED: usize = 64;

/// Changed files that the last scan left out, because they are ignored or beyond the entry cap.
/// Programs that keep replacing them do not need a scan every time.
#[derive(Debug, Default)]
pub(super) struct UnlistedFiles {
    /// Relative to the project root.
    paths: HashSet<PathBuf>,
    scanned: Option<Instant>,
}

impl UnlistedFiles {
    fn new(paths: HashSet<PathBuf>, files: &[ProjectFile], now: Instant) -> Self {
        // On disks that ignore case, the old name of `Readme.md` still exists after a rename to
        // `README.md`. It must not count as another file.
        let listed = |path: &PathBuf| {
            let path = path.to_string_lossy().replace('\\', "/").to_lowercase();
            files
                .iter()
                .any(|file| file.relative_path.to_lowercase() == path)
        };
        Self {
            paths: paths.into_iter().filter(|path| !listed(path)).collect(),
            scanned: Some(now),
        }
    }

    fn contains(&self, path: &Path, now: Instant) -> bool {
        self.paths.contains(path)
            && self
                .scanned
                .is_some_and(|scanned| now.saturating_duration_since(scanned) < UNLISTED_FOR)
    }
}

/// Rebuilds the list from scratch.
pub(super) fn rebuild(ws: &mut CresoWorkspace, cx: &Context<'_, CresoWorkspace>) {
    scan(ws, HashSet::new(), false, cx);
}

/// Rebuilds the list after `changes` on disk, unless they only replaced known files.
pub(super) fn apply_changes(
    ws: &mut CresoWorkspace,
    changes: &ExplorerChanges,
    cx: &Context<'_, CresoWorkspace>,
) {
    if !changes.affects_quick_open() {
        return;
    }
    match changes.quick_open_files() {
        Some(paths) => apply_files(ws, paths.clone(), cx),
        None => rebuild(ws, cx),
    }
}

/// Updates the list after `paths`, relative to the project root, were written, created, or
/// removed.
pub(crate) fn apply_files(
    ws: &mut CresoWorkspace,
    paths: HashSet<PathBuf>,
    cx: &Context<'_, CresoWorkspace>,
) {
    let explorer = &ws.explorer;
    let now = Instant::now();
    let known = paths.iter().all(|path| {
        explorer.quick_open_unlisted.contains(path, now)
            || lists_all_files(&explorer.quick_open_files, [path])
    });
    scan(ws, paths, known, cx);
}

/// Scans the project after `changed` files. When all of them are `known`, listed or left out by
/// the last scan, only when one does not exist anymore.
fn scan(
    ws: &mut CresoWorkspace,
    changed: HashSet<PathBuf>,
    known: bool,
    cx: &Context<'_, CresoWorkspace>,
) {
    let Some(root) = ws.explorer.root_path().map(Path::to_path_buf) else {
        return;
    };
    ws.explorer.quick_open_index_dirty = ws.explorer.quick_open_index_task.is_some();
    if ws.explorer.quick_open_index_dirty {
        return;
    }
    let respect_gitignore = ws.config.explorer_respect_gitignore;
    let mut candidates = ws.explorer.quick_open_unlisted.paths.clone();
    if candidates.len() > MAX_UNLISTED {
        candidates.clear();
    }
    ws.explorer.quick_open_index_task = Some(cx.spawn(async move |this, cx| {
        let scanned = cx
            .background_executor()
            .spawn(async move {
                #[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
                let exists = |path: &PathBuf| root.join(path).is_file();
                if known && changed.iter().all(exists) {
                    return None;
                }
                // Checked before the scan: a file created while it runs may still be added.
                candidates.extend(changed);
                candidates.retain(exists);
                let files = scan_project_files(&root, DEFAULT_MAX_INDEX_ENTRIES, respect_gitignore);
                let unlisted = UnlistedFiles::new(candidates, &files, Instant::now());
                Some((files, unlisted))
            })
            .await;
        let _ = this.update(cx, |ws, cx| {
            ws.explorer.quick_open_index_task.take();
            let rebuilt = scanned.is_some();
            if let Some((files, unlisted)) = scanned {
                ws.explorer.quick_open_files = Arc::new(files);
                ws.explorer.quick_open_unlisted = unlisted;
            }
            if ws.explorer.quick_open_index_dirty {
                rebuild(ws, cx);
            }
            if rebuilt {
                cx.notify();
            }
        });
    }));
}

impl ExplorerWorkspaceState {
    /// The files of the project, or `None` while they are listed for the first time.
    pub(crate) fn listed_files(&self) -> Option<Arc<Vec<ProjectFile>>> {
        let is_reading = self.quick_open_files.is_empty() && self.quick_open_index_task.is_some();
        (!is_reading).then(|| Arc::clone(&self.quick_open_files))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlisted_files_expire_and_never_differ_from_a_listed_one_by_case() {
        let files = [ProjectFile {
            full_path: "/repo/docs/readme.md".into(),
            relative_path: "docs/readme.md".to_owned(),
            language: creso_core::LanguageId::Markdown,
        }];
        let [log, readme] = ["app.log", "docs/README.md"].map(PathBuf::from);
        let now = Instant::now();
        let unlisted = UnlistedFiles::new([log.clone(), readme.clone()].into(), &files, now);
        assert!(unlisted.contains(&log, now));
        assert!(!unlisted.contains(&readme, now));
        assert!(!unlisted.contains(&log, now + UNLISTED_FOR));
        assert!(!UnlistedFiles::default().contains(&log, now));
    }
}
