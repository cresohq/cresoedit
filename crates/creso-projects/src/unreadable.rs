//! Counts what a project walk could not read, so a list with gaps can say so.

use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use tracing::debug;

/// Files and folders skipped in one walk, counted from its threads.
#[derive(Debug, Default)]
pub(crate) struct UnreadableCount(AtomicUsize);

impl UnreadableCount {
    /// Counts `path`, unless it was removed while the walk ran.
    pub(crate) fn note(&self, path: &Path, err: &io::Error) {
        if err.kind() != ErrorKind::NotFound {
            debug!(path = %path.display(), %err, "Skipped an unreadable file");
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Counts an entry the walk itself could not read, usually a folder.
    pub(crate) fn note_walk(&self, err: &ignore::Error) {
        if err
            .io_error()
            .is_some_and(|io| io.kind() != ErrorKind::NotFound)
        {
            debug!(%err, "Skipped an unreadable folder");
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(crate) fn get(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_but_a_file_removed_during_the_walk_counts() {
        let count = UnreadableCount::default();
        let path = Path::new("/p/a.txt");
        count.note(path, &ErrorKind::NotFound.into());
        count.note_walk(&ignore::Error::Io(ErrorKind::NotFound.into()));
        // A bad line in an ignore file hides nothing that could not be read.
        count.note_walk(&ignore::Error::InvalidDefinition);
        assert_eq!(count.get(), 0);
        count.note(path, &ErrorKind::PermissionDenied.into());
        assert_eq!(count.get(), 1);
        count.note_walk(&ignore::Error::Io(ErrorKind::PermissionDenied.into()));
        assert_eq!(count.get(), 2);
    }
}
