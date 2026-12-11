//! Incremental symbol index updates for changed files and directories.
//!
//! A changed path can be a file or a whole directory (rename, move, `rm -r`, a checkout that
//! replaces a folder). Every update first drops all indexed files at or below the changed path,
//! then re-indexes what is on disk there now with the same walk settings as the full build, so
//! ignore rules and the file limit match [`SymbolIndex::build_for_project`].
//!
//! The disk work ([`SymbolIndex::scan_changes`]) only needs `&self`, so callers can run it under a
//! read lock and hold the write lock just for [`SymbolIndex::apply_changes`].

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::composer::ComposerAutoload;
use super::{MAX_INDEXED_FILES, SymbolDef, SymbolIndex, scan_symbol_files};

/// File names whose change reloads the Composer autoload map instead of being indexed.
const COMPOSER_FILE_NAMES: [&str; 3] = [
    "composer.json",
    "autoload_psr4.php",
    "autoload_classmap.php",
];

/// Changes read from disk for a batch of changed paths, ready for [`SymbolIndex::apply_changes`].
#[derive(Debug, Default)]
pub struct SymbolIndexChanges {
    /// Project root of the index the changes were read for.
    root: PathBuf,
    /// Changed paths: every indexed file at or below one of them is dropped.
    removed_roots: Vec<PathBuf>,
    /// Files found on disk at or below the changed paths, with their symbols.
    files: Vec<(PathBuf, Vec<SymbolDef>)>,
    /// Reloaded Composer autoload map, when a Composer file was among the changes.
    composer: Option<ComposerAutoload>,
}

impl SymbolIndex {
    /// Re-indexes a batch of changed files or directories from disk.
    ///
    /// Everything indexed at or below a changed path is dropped first, so renamed, moved, or
    /// deleted directories leave no stale symbols behind.
    pub fn update_files(&mut self, paths: &[PathBuf]) {
        let changes = self.scan_changes(paths);
        self.apply_changes(changes);
    }

    /// Re-indexes a single changed file or directory from disk (see [`Self::update_files`]).
    pub fn update_file(&mut self, path: &Path) {
        self.update_files(&[path.to_path_buf()]);
    }

    /// Reads the current disk state of `paths` without changing the index.
    ///
    /// Walks from the project root, but only into the changed paths and their ancestors, so the
    /// same `.gitignore`, `.ignore`, global, and exclude rules apply as in the full build.
    #[must_use]
    pub fn scan_changes(&self, paths: &[PathBuf]) -> SymbolIndexChanges {
        let composer = paths
            .iter()
            .any(|path| self.affects_composer(path))
            .then(|| ComposerAutoload::load(&self.root));
        let targets: Vec<PathBuf> = paths
            .iter()
            .filter(|path| path.starts_with(&self.root) && !is_composer_file(path))
            .cloned()
            .collect();
        let files = if targets.is_empty() || self.root.as_os_str().is_empty() {
            Vec::new()
        } else {
            scan_symbol_files(&self.root, Some(Arc::from(targets)), self.include_ignored)
        };
        SymbolIndexChanges {
            root: self.root.clone(),
            removed_roots: paths.to_vec(),
            files,
            composer,
        }
    }

    /// Applies changes from [`Self::scan_changes`] to the index.
    ///
    /// Files that were not indexed before are only added while the index holds fewer than the
    /// full build's file limit. Changes read for another project root are ignored (the index was
    /// replaced or reset in between).
    pub fn apply_changes(&mut self, changes: SymbolIndexChanges) {
        if changes.root != self.root {
            return;
        }
        if let Some(composer) = changes.composer {
            self.composer = composer;
        }
        let stale: Vec<PathBuf> = self
            .file_ids
            .keys()
            .filter(|indexed| {
                changes
                    .removed_roots
                    .iter()
                    .any(|root| indexed.starts_with(root))
            })
            .cloned()
            .collect();
        for path in &stale {
            self.remove_file(path);
        }
        for (path, symbols) in changes.files {
            if self.file_ids.len() >= MAX_INDEXED_FILES {
                break;
            }
            self.insert_file_symbols(path, symbols);
        }
    }

    /// Returns `true` when a change at `path` can change the Composer autoload map.
    fn affects_composer(&self, path: &Path) -> bool {
        is_composer_file(path)
            || self.root.join("composer.json").starts_with(path)
            || self.root.join("vendor/composer").starts_with(path)
    }
}

/// Returns `true` when `path` names a Composer autoload file.
fn is_composer_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| COMPOSER_FILE_NAMES.contains(&name))
}

#[cfg(test)]
mod tests;
