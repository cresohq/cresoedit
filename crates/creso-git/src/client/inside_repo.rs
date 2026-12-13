//! Confines repository-relative paths to the working tree before they are read or written.

use std::path::{Component, Path, PathBuf};

use super::GitRepo;
use crate::GitError;

impl GitRepo {
    /// Ensures `rel_path` resolves inside this repository and returns the absolute path.
    ///
    /// The path is normalized lexically first, so `missing/../../file` is rejected even when
    /// `missing` does not exist. The deepest existing ancestor is then canonicalized, so a
    /// symlink inside the repository cannot redirect the path outside of it.
    pub(super) fn resolve_inside_repo(&self, rel_path: &str) -> Result<PathBuf, GitError> {
        let outside = || GitError::OutsideRepository(self.root.join(rel_path));
        let normalized = normalize_relative(Path::new(rel_path)).ok_or_else(outside)?;
        let full = self.root.join(normalized);
        if !resolves_inside(&self.root, &full) {
            return Err(outside());
        }
        Ok(full)
    }
}

/// Lexically normalizes a relative path, returning `None` when it is empty, absolute, or
/// climbs above its starting directory with `..`.
fn normalize_relative(path: &Path) -> Option<PathBuf> {
    let mut parts: Vec<&std::ffi::OsStr> = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.iter().collect())
}

/// Checks that the deepest existing ancestor of `full` (or `full` itself) canonicalizes to a
/// path under `root`. A dangling symlink on the way is treated as escaping.
fn resolves_inside(root: &Path, full: &Path) -> bool {
    if creso_ssh::is_remote(root) {
        // Symlinks on the host are resolved there; not connected counts as escaping.
        return full.starts_with(root) && super::remote::resolves_inside(root, full);
    }
    for ancestor in full.ancestors() {
        if ancestor.symlink_metadata().is_err() {
            continue;
        }
        return ancestor
            .canonicalize()
            .is_ok_and(|canonical| canonical.starts_with(root));
    }
    false
}

#[cfg(test)]
mod tests;
