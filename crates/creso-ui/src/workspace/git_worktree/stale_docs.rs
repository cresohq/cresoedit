//! Tabs whose file changed on disk while they had unsaved edits. They are not saved over it.

use std::collections::HashMap;

use creso_core::DocumentId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reason {
    /// Another program wrote the file. The tab still knows the text its edits started from.
    ChangedOutside,
    /// The edits come from a backup made before the file changed: the tab took the file's
    /// current text as its saved text, so finding that text again proves nothing.
    OutdatedBackup,
}

/// The marked tabs.
#[derive(Debug, Default)]
pub(in crate::workspace) struct StaleDocs(HashMap<DocumentId, Reason>);

impl StaleDocs {
    pub(in crate::workspace) fn contains(&self, id: DocumentId) -> bool {
        self.0.contains_key(&id)
    }

    pub(in crate::workspace) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Marks a tab whose file another program changed. `true` when it was not marked yet.
    pub(in crate::workspace) fn mark(&mut self, id: DocumentId) -> bool {
        if self.contains(id) {
            return false;
        }
        self.0.insert(id, Reason::ChangedOutside);
        true
    }

    /// Marks a tab restored from a backup that is older than its file.
    pub(in crate::workspace) fn mark_restored(&mut self, id: DocumentId) {
        self.0.insert(id, Reason::OutdatedBackup);
    }

    /// Forgets a tab that was saved, reloaded, or closed. `true` when it was marked.
    pub(in crate::workspace) fn remove(&mut self, id: DocumentId) -> bool {
        self.0.remove(&id).is_some()
    }

    /// The file has the tab's saved text again. `true` when that clears the tab's mark.
    pub(in crate::workspace) fn changed_back(&mut self, id: DocumentId) -> bool {
        self.0.get(&id) == Some(&Reason::ChangedOutside) && self.remove(id)
    }
}

#[cfg(test)]
mod tests {
    use super::{DocumentId, StaleDocs};

    #[test]
    fn a_file_that_changed_back_clears_only_an_outside_change() {
        let (outside, restored) = (DocumentId::new(1), DocumentId::new(2));
        let mut stale = StaleDocs::default();
        assert!(stale.mark(outside));
        assert!(!stale.mark(outside));
        stale.mark_restored(restored);
        // Another change does not make the backup's base known.
        assert!(!stale.mark(restored));

        assert!(stale.changed_back(outside));
        assert!(!stale.contains(outside));
        assert!(!stale.changed_back(outside));
        assert!(!stale.changed_back(restored));
        assert!(stale.contains(restored));
        assert!(stale.remove(restored));
        assert!(stale.is_empty());
    }
}
