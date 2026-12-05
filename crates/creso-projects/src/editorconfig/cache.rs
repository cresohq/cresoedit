//! Thread-safe per-directory cache of parsed `.editorconfig` files.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use tracing::warn;

use super::parse::EditorConfigFile;
use super::resolve::{EditorConfigProperties, resolve_properties};

/// File name EditorConfig looks for in every directory.
pub const EDITORCONFIG_FILE_NAME: &str = ".editorconfig";

/// Larger `.editorconfig` files are ignored.
const MAX_FILE_BYTES: u64 = 1024 * 1024;

type DirEntries = HashMap<PathBuf, Option<Arc<EditorConfigFile>>>;

/// Caches the parsed `.editorconfig` of each directory, including "no file here", so repeated
/// lookups in projects without `.editorconfig` cost one map lookup per directory.
///
/// Cloning shares the cache. [`Self::resolve`] reads files and must run off the UI thread;
/// [`Self::invalidate_dir`] and [`Self::clear`] only touch the map.
#[derive(Debug, Clone, Default)]
pub struct EditorConfigCache {
    dirs: Arc<Mutex<DirEntries>>,
}

impl EditorConfigCache {
    /// Effective properties for the file at `path`, reading uncached `.editorconfig` files.
    pub fn resolve(&self, path: &Path) -> EditorConfigProperties {
        resolve_properties(path, |dir| self.load(dir))
    }

    /// Forgets the cached file of `dir` (after its `.editorconfig` changed).
    pub fn invalidate_dir(&self, dir: &Path) {
        self.lock().remove(dir);
    }

    /// Forgets every cached directory.
    pub fn clear(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, DirEntries> {
        self.dirs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn load(&self, dir: &Path) -> Option<Arc<EditorConfigFile>> {
        if let Some(entry) = self.lock().get(dir) {
            return entry.clone();
        }
        let entry = read_file(&dir.join(EDITORCONFIG_FILE_NAME)).map(Arc::new);
        self.lock().insert(dir.to_path_buf(), entry.clone());
        entry
    }
}

/// Whether `path` names an `.editorconfig` file.
pub fn is_editorconfig_path(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name == EDITORCONFIG_FILE_NAME)
}

fn read_file(path: &Path) -> Option<EditorConfigFile> {
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == ErrorKind::NotFound => return None,
        Err(err) => {
            warn!(path = %path.display(), %err, "Cannot read .editorconfig");
            return None;
        }
    };
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
        return None;
    }
    match std::fs::read_to_string(path) {
        Ok(text) => Some(EditorConfigFile::parse(&text)),
        Err(err) => {
            warn!(path = %path.display(), %err, "Cannot read .editorconfig");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::path::Path;

    use super::{EditorConfigCache, is_editorconfig_path};

    #[test]
    fn caches_per_directory_until_invalidated() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        std::fs::create_dir(root.join("src"))?;
        std::fs::write(
            root.join(".editorconfig"),
            "root = true\n[*]\nindent_size = 3\n",
        )?;
        let file = root.join("src").join("main.rs");
        let cache = EditorConfigCache::default();
        assert_eq!(cache.resolve(&file).indent_size, Some(3));

        std::fs::write(
            root.join(".editorconfig"),
            "root = true\n[*]\nindent_size = 5\n",
        )?;
        assert_eq!(
            cache.resolve(&file).indent_size,
            Some(3),
            "served from cache"
        );

        cache.invalidate_dir(root);
        assert_eq!(cache.resolve(&file).indent_size, Some(5));

        std::fs::write(
            root.join("src").join(".editorconfig"),
            "[*.rs]\nindent_size = 7\n",
        )?;
        assert_eq!(
            cache.resolve(&file).indent_size,
            Some(5),
            "missing file cached"
        );
        cache.clear();
        assert_eq!(cache.resolve(&file).indent_size, Some(7));
        Ok(())
    }

    #[test]
    fn recognizes_editorconfig_paths() {
        assert!(is_editorconfig_path(Path::new("/repo/.editorconfig")));
        assert!(!is_editorconfig_path(Path::new("/repo/editorconfig")));
        assert!(!is_editorconfig_path(Path::new("/repo/.editorconfig/x")));
    }
}
