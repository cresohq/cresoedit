//! Following a folder that was renamed: rewriting stored paths and moving the data that
//! CresoEdit keeps under a name derived from the folder's path.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Most names tried for data that is in the way of moved data.
const MAX_ASIDE_ATTEMPTS: u32 = 10_000;

/// A folder that moved from one absolute path to another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderMove {
    from: PathBuf,
    to: PathBuf,
}

impl FolderMove {
    /// The folder at `from` is now at `to`.
    #[must_use]
    pub fn new(from: impl Into<PathBuf>, to: impl Into<PathBuf>) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
        }
    }

    /// Where the folder was.
    #[must_use]
    pub fn from(&self) -> &Path {
        &self.from
    }

    /// Where the folder is now.
    #[must_use]
    pub fn to(&self) -> &Path {
        &self.to
    }

    /// Whether `path` is the moved folder or was inside it.
    #[must_use]
    pub fn affects(&self, path: &Path) -> bool {
        path.starts_with(&self.from)
    }

    /// The new location of `path`, or `None` when the move does not affect it.
    #[must_use]
    pub fn rebase(&self, path: &Path) -> Option<PathBuf> {
        let rest = path.strip_prefix(&self.from).ok()?;
        // Joining an empty path would add a trailing separator.
        Some(if rest.as_os_str().is_empty() {
            self.to.clone()
        } else {
            self.to.join(rest)
        })
    }

    /// Replaces `path` with its new location. Returns whether it changed.
    pub fn apply(&self, path: &mut PathBuf) -> bool {
        let Some(next) = self.rebase(path) else {
            return false;
        };
        *path = next;
        true
    }

    /// Rewrites the keys of `map` that name an affected path. Returns whether any changed.
    pub fn apply_to_keys<V>(&self, map: &mut BTreeMap<String, V>) -> bool {
        let moved: Vec<(String, String)> = map
            .keys()
            .filter_map(|key| {
                let next = self.rebase(Path::new(key))?;
                Some((key.clone(), next.to_str()?.to_owned()))
            })
            .collect();
        for (old, new) in &moved {
            if let Some(value) = map.remove(old) {
                map.insert(new.clone(), value);
            }
        }
        !moved.is_empty()
    }
}

/// Renames the file or folder `from` to `to`; `Ok(false)` when there is nothing at `from`.
///
/// Whatever is at `to` belongs to an earlier folder of that name. It is kept beside it under a
/// free name ending in `.replaced-<n>`, never overwritten.
///
/// # Errors
///
/// Returns the I/O error when a rename fails.
pub fn move_stored_data(from: &Path, to: &Path) -> io::Result<bool> {
    if from == to || !entry_exists(from)? {
        return Ok(false);
    }
    if entry_exists(to)? {
        fs::rename(to, free_aside_path(to)?)?;
    }
    fs::rename(from, to)?;
    Ok(true)
}

fn free_aside_path(path: &Path) -> io::Result<PathBuf> {
    let name = path.file_name().unwrap_or_default();
    for n in 1..=MAX_ASIDE_ATTEMPTS {
        let mut aside = name.to_os_string();
        aside.push(format!(".replaced-{n}"));
        let candidate = path.with_file_name(aside);
        if !entry_exists(&candidate)? {
            return Ok(candidate);
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

fn entry_exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::error::Error;
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::{FolderMove, move_stored_data};

    #[test]
    fn only_paths_in_the_folder_follow_it() {
        let moved = FolderMove::new("/code/app", "/code/shop");
        assert_eq!(
            moved.rebase(Path::new("/code/app")),
            Some(PathBuf::from("/code/shop"))
        );
        assert_eq!(
            moved.rebase(Path::new("/code/app/src/main.rs")),
            Some(PathBuf::from("/code/shop/src/main.rs"))
        );
        assert_eq!(moved.rebase(Path::new("/code/app-two/main.rs")), None);
        assert_eq!(moved.rebase(Path::new("/code")), None);
    }

    #[test]
    fn map_keys_follow_the_folder() {
        let moved = FolderMove::new("/code/app", "/code/shop");
        let mut map = BTreeMap::from([
            (String::from("/code/app"), 1),
            (String::from("/code/app-two"), 2),
        ]);
        assert!(moved.apply_to_keys(&mut map));
        assert!(!moved.apply_to_keys(&mut map));
        assert_eq!(map.get("/code/shop"), Some(&1));
        assert_eq!(map.get("/code/app-two"), Some(&2));
        assert_eq!(map.len(), 2);
    }

    #[test]
    fn data_in_the_way_is_kept() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let (from, to) = (dir.path().join("a"), dir.path().join("b"));
        assert!(!move_stored_data(&from, &to)?);
        fs::write(&from, "new")?;
        fs::write(&to, "earlier")?;
        assert!(move_stored_data(&from, &to)?);
        assert_eq!(fs::read_to_string(&to)?, "new");
        assert_eq!(
            fs::read_to_string(dir.path().join("b.replaced-1"))?,
            "earlier"
        );
        assert!(!from.exists());
        Ok(())
    }
}
