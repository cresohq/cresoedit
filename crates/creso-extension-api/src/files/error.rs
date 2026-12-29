//! Why a file could not be saved.

use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// Why a save did not happen. The file keeps its old content in every case, except when writing
/// into a file that cannot be replaced (see [`super::atomic_write_with_policy`]) fails halfway.
#[derive(Debug)]
#[non_exhaustive]
pub enum SaveError {
    /// A filesystem operation failed.
    Io(io::Error),
    /// The file is not writable (permissions or an access list); nothing was written. Saving
    /// again with [`super::ReadOnlyPolicy::Overwrite`] replaces it anyway.
    #[non_exhaustive]
    ReadOnly {
        /// The file the save was aimed at.
        path: PathBuf,
    },
    /// The file is locked against any change (locked in Finder, an immutable flag, or on
    /// Windows held open by another program); nothing was written.
    #[non_exhaustive]
    Locked {
        /// The file the save was aimed at.
        path: PathBuf,
    },
    /// The path is a symlink whose target does not exist; nothing was written.
    #[non_exhaustive]
    DanglingSymlink {
        /// The symlink the save was aimed at.
        link: PathBuf,
        /// Why the link could not be resolved.
        source: io::Error,
    },
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "I/O error: {error}"),
            Self::ReadOnly { path } => write!(f, "{} is read-only", plain(path)),
            Self::Locked { path } => write!(f, "{} is locked", plain(path)),
            Self::DanglingSymlink { link, .. } => {
                write!(
                    f,
                    "{} is a symlink to a file that does not exist",
                    plain(link)
                )
            }
        }
    }
}

impl Error for SaveError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(source) | Self::DanglingSymlink { source, .. } => Some(source),
            Self::ReadOnly { .. } | Self::Locked { .. } => None,
        }
    }
}

impl From<io::Error> for SaveError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// `path` as text, without the prefix of canonical Windows paths (`\\?\C:\src` as `C:\src`).
fn plain(path: &Path) -> String {
    let text = path.display().to_string();
    if !cfg!(windows) {
        return text;
    }
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}");
    }
    match text.strip_prefix(r"\\?\") {
        // Other verbatim forms (`\\?\Volume{…}`) have no plain spelling.
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest.to_owned(),
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{SaveError, plain};

    #[test]
    fn messages_name_the_file() {
        let path = || "notes.txt".into();
        assert_eq!(
            SaveError::ReadOnly { path: path() }.to_string(),
            "notes.txt is read-only"
        );
        assert_eq!(
            SaveError::Locked { path: path() }.to_string(),
            "notes.txt is locked"
        );
    }

    #[test]
    fn canonical_windows_paths_read_like_the_user_wrote_them() {
        for (path, windows) in [
            (r"\\?\C:\src\a.txt", r"C:\src\a.txt"),
            (r"\\?\UNC\server\share\a.txt", r"\\server\share\a.txt"),
            (r"\\?\Volume{1}\a.txt", r"\\?\Volume{1}\a.txt"),
            (r"C:\a.txt", r"C:\a.txt"),
        ] {
            let expected = if cfg!(windows) { windows } else { path };
            assert_eq!(plain(Path::new(path)), expected);
        }
    }
}
