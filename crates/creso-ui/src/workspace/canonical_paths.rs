//! Memoized `canonicalize` for UI-thread path matching (Explorer reveal, Git repository lookup).
//!
//! `realpath` stats every path component, and the Explorer resolves the active document on every
//! render. Each distinct path is resolved once; failures are not cached so a file that appears
//! later still resolves.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Upper bound before the memo is dropped and rebuilt (open tabs + edited files stay far below).
const MAX_ENTRIES: usize = 512;

#[derive(Debug, Default)]
pub(crate) struct CanonicalPathCache {
    entries: RefCell<HashMap<PathBuf, PathBuf>>,
}

impl CanonicalPathCache {
    /// Returns the canonical form of `path`, resolving each distinct path at most once.
    #[expect(
        clippy::disallowed_methods,
        reason = "legacy UI-thread I/O: one realpath per distinct path, memoized"
    )]
    pub(crate) fn canonicalize(&self, path: &Path) -> Option<PathBuf> {
        if let Some(hit) = self.entries.borrow().get(path) {
            return Some(hit.clone());
        }
        let resolved = path.canonicalize().ok()?;
        let mut entries = self.entries.borrow_mut();
        if entries.len() >= MAX_ENTRIES {
            entries.clear();
        }
        entries.insert(path.to_path_buf(), resolved.clone());
        Some(resolved)
    }

    /// Forgets every resolved path (e.g. when another project opens).
    pub(crate) fn clear(&mut self) {
        self.entries.get_mut().clear();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::CanonicalPathCache;

    #[test]
    fn resolves_once_and_skips_missing_paths() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("a.txt");
        let cache = CanonicalPathCache::default();
        assert_eq!(cache.canonicalize(&file), None);

        fs::write(&file, "x")?;
        let resolved = cache
            .canonicalize(&file)
            .ok_or("expected a canonical path")?;
        assert_eq!(resolved, file.canonicalize()?);

        // Served from the memo even after the file is gone.
        fs::remove_file(&file)?;
        assert_eq!(cache.canonicalize(&file), Some(resolved));
        Ok(())
    }

    #[test]
    fn clear_forgets_resolved_paths() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("a.txt");
        fs::write(&file, "x")?;
        let mut cache = CanonicalPathCache::default();
        assert!(cache.canonicalize(&file).is_some());
        fs::remove_file(&file)?;
        cache.clear();
        assert_eq!(cache.canonicalize(&file), None);
        Ok(())
    }
}
