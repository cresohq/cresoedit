//! The list of archived chats, which knows whether it may have changed.

use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};

use super::ArchivedChat;

/// Changes whenever a list of archived chats may have changed. Two lists never share one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveRevision(u64);

impl ArchiveRevision {
    fn next() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Self(LAST.fetch_add(1, Ordering::Relaxed))
    }
}

/// The archived chats. Any write access counts as a change.
#[derive(Debug, Clone)]
pub(super) struct ArchiveList {
    chats: Vec<ArchivedChat>,
    revision: ArchiveRevision,
}

impl ArchiveList {
    pub(super) const fn revision(&self) -> ArchiveRevision {
        self.revision
    }
}

impl Default for ArchiveList {
    fn default() -> Self {
        Self {
            chats: Vec::new(),
            revision: ArchiveRevision::next(),
        }
    }
}

impl Deref for ArchiveList {
    type Target = Vec<ArchivedChat>;

    fn deref(&self) -> &Self::Target {
        &self.chats
    }
}

impl DerefMut for ArchiveList {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.revision = ArchiveRevision::next();
        &mut self.chats
    }
}
