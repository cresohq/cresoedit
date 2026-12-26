//! Saving a file without write permission: the answers to "File is read-only – overwrite
//! anyway?" per tab, so Instant autosave neither asks again on every keystroke nor writes the
//! file behind the user's back.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};

use creso_core::{DocumentId, ReadOnlyPolicy};

/// The question a save of a read-only file asks.
pub(in crate::workspace) const QUESTION: creso_i18n::Key =
    tr_key!("workspace.read_only.file_is_read_only_overwrite_anyway");

/// The answers to `QUESTION` per tab, for the file the tab saves to.
#[derive(Debug, Default)]
pub(in crate::workspace) struct ReadOnlySaves {
    /// Tabs with the question open, and whether a save that asked wants to close the tab.
    asking: HashMap<DocumentId, bool>,
    /// Tabs whose read-only file the user chose to overwrite.
    overwrite: HashMap<DocumentId, PathBuf>,
    /// Tabs whose read-only file the user chose to keep: autosave leaves them unsaved until the
    /// next explicit save asks again.
    declined: HashMap<DocumentId, PathBuf>,
}

impl ReadOnlySaves {
    /// What a save of `doc_id` to `path` does with a read-only file.
    pub(in crate::workspace) fn policy(&self, doc_id: DocumentId, path: &Path) -> ReadOnlyPolicy {
        if self
            .overwrite
            .get(&doc_id)
            .is_some_and(|known| known == path)
        {
            ReadOnlyPolicy::Overwrite
        } else {
            ReadOnlyPolicy::Refuse
        }
    }

    /// Starts asking for `doc_id`; `false` while the question is already open, which then also
    /// closes the tab after saving when this save (`close_after`) wants that.
    pub(in crate::workspace) fn begin_asking(
        &mut self,
        doc_id: DocumentId,
        close_after: bool,
    ) -> bool {
        match self.asking.entry(doc_id) {
            Entry::Occupied(mut open) => {
                *open.get_mut() |= close_after;
                false
            }
            Entry::Vacant(slot) => {
                slot.insert(close_after);
                true
            }
        }
    }

    /// Records the answer for `doc_id` and its file `path`. Returns whether a save that asked
    /// wants to close the tab.
    pub(in crate::workspace) fn answer(
        &mut self,
        doc_id: DocumentId,
        path: PathBuf,
        overwrite: bool,
    ) -> bool {
        let close_after = self.asking.remove(&doc_id).unwrap_or(false);
        if overwrite {
            self.declined.remove(&doc_id);
            self.overwrite.insert(doc_id, path);
        } else {
            self.overwrite.remove(&doc_id);
            self.declined.insert(doc_id, path);
        }
        close_after
    }

    /// A save that overwrote `doc_id`'s read-only file failed (a directory without write
    /// permission): autosave stops trying until the next explicit save asks again.
    pub(in crate::workspace) fn overwrite_failed(&mut self, doc_id: DocumentId) {
        if let Some(path) = self.overwrite.remove(&doc_id) {
            self.declined.insert(doc_id, path);
        }
    }

    /// Whether Instant autosave skips `doc_id` saving to `path`: the user kept the read-only
    /// file. Two lookups in empty maps in the usual case.
    pub(in crate::workspace) fn autosave_paused(
        &self,
        doc_id: DocumentId,
        path: Option<&Path>,
    ) -> bool {
        !self.declined.is_empty()
            && path.is_some_and(|path| self.declined.get(&doc_id).is_some_and(|kept| kept == path))
    }

    /// An explicit save (⌘S) of `doc_id` asks again instead of staying paused.
    pub(in crate::workspace) fn retry(&mut self, doc_id: DocumentId) {
        self.declined.remove(&doc_id);
    }

    /// Forgets `doc_id` (its tab closed).
    pub(in crate::workspace) fn forget(&mut self, doc_id: DocumentId) {
        self.asking.remove(&doc_id);
        self.overwrite.remove(&doc_id);
        self.declined.remove(&doc_id);
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use creso_core::{DocumentId, ReadOnlyPolicy};

    use super::ReadOnlySaves;

    #[test]
    fn the_question_is_asked_once_until_answered() {
        let mut saves = ReadOnlySaves::default();
        let doc = DocumentId::new(1);
        assert!(saves.begin_asking(doc, false));
        assert!(!saves.begin_asking(doc, true));
        assert!(!saves.begin_asking(doc, false));
        assert!(
            saves.answer(doc, PathBuf::from("/a.txt"), false),
            "a save wanted to close"
        );
        assert!(saves.begin_asking(doc, false));
        assert!(!saves.answer(doc, PathBuf::from("/a.txt"), true));
    }

    #[test]
    fn a_failed_overwrite_pauses_autosave() {
        let mut saves = ReadOnlySaves::default();
        let doc = DocumentId::new(1);
        let path = Path::new("/a.txt");
        saves.answer(doc, path.to_path_buf(), true);
        saves.overwrite_failed(doc);
        assert_eq!(saves.policy(doc, path), ReadOnlyPolicy::Refuse);
        assert!(saves.autosave_paused(doc, Some(path)));
    }

    #[test]
    fn overwrite_applies_to_the_confirmed_file_only() {
        let mut saves = ReadOnlySaves::default();
        let doc = DocumentId::new(1);
        let path = Path::new("/a.txt");
        assert_eq!(saves.policy(doc, path), ReadOnlyPolicy::Refuse);
        saves.answer(doc, path.to_path_buf(), true);
        assert_eq!(saves.policy(doc, path), ReadOnlyPolicy::Overwrite);
        assert_eq!(
            saves.policy(doc, Path::new("/b.txt")),
            ReadOnlyPolicy::Refuse
        );
        assert_eq!(
            saves.policy(DocumentId::new(2), path),
            ReadOnlyPolicy::Refuse
        );
        assert!(!saves.autosave_paused(doc, Some(path)));
        saves.forget(doc);
        assert_eq!(saves.policy(doc, path), ReadOnlyPolicy::Refuse);
    }

    #[test]
    fn declining_pauses_autosave_until_an_explicit_save() {
        let mut saves = ReadOnlySaves::default();
        let doc = DocumentId::new(1);
        let path = Path::new("/a.txt");
        assert!(!saves.autosave_paused(doc, Some(path)));
        saves.answer(doc, path.to_path_buf(), true);
        saves.answer(doc, path.to_path_buf(), false);
        assert_eq!(saves.policy(doc, path), ReadOnlyPolicy::Refuse);
        assert!(saves.autosave_paused(doc, Some(path)));
        assert!(!saves.autosave_paused(doc, Some(Path::new("/b.txt"))));
        assert!(!saves.autosave_paused(doc, None));
        saves.retry(doc);
        assert!(!saves.autosave_paused(doc, Some(path)));
    }
}
