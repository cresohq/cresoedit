//! Pure Rust tab session management (open documents, deduplication, active focus).

use std::path::{Path, PathBuf};

use crate::{CoreError, Document, DocumentId, LanguageId};

/// Outcome of requesting to open a file in [`TabManager`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenOutcome {
    /// A new tab was created for the document.
    Opened(DocumentId),
    /// The file was already open; the existing tab was activated instead.
    FocusedExisting(DocumentId),
}

/// Maximum number of recently closed tabs remembered for "Reopen Closed Tab".
const MAX_CLOSED_TAB_HISTORY: usize = 30;

/// Snapshot of a closed tab so it can be restored via "Reopen Closed Tab" (`Cmd+Shift+W`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedTabEntry {
    /// On-disk path for file-backed tabs, or `None` for untitled/scratch buffers.
    pub path: Option<PathBuf>,
    /// Display title preserved for untitled/scratch buffers.
    pub title: String,
    /// Detected language of the closed buffer.
    pub language: LanguageId,
    /// Saved text content when reopening an unsaved untitled/scratch tab.
    pub content: Option<String>,
}

/// Manages the ordered list of open [`Document`] tabs and the active selection.
#[derive(Debug, Default)]
pub struct TabManager {
    documents: Vec<Document>,
    active_index: Option<usize>,
    mru: Vec<DocumentId>,
    closed_history: Vec<ClosedTabEntry>,
    next_id: u64,
    next_untitled: usize,
}

impl TabManager {
    /// Creates an empty tab manager with no open documents.
    pub const fn new() -> Self {
        Self {
            documents: Vec::new(),
            active_index: None,
            mru: Vec::new(),
            closed_history: Vec::new(),
            next_id: 1,
            next_untitled: 1,
        }
    }

    fn touch_mru(&mut self, id: DocumentId) {
        self.mru.retain(|&existing| existing != id);
        self.mru.insert(0, id);
    }

    /// Allocates the next unique [`DocumentId`].
    const fn allocate_id(&mut self) -> DocumentId {
        let id = DocumentId::new(self.next_id);
        self.next_id += 1;
        id
    }

    /// Opens a new empty untitled tab and makes it active.
    pub fn new_untitled(&mut self, language: LanguageId) -> DocumentId {
        let id = self.allocate_id();
        let number = self.next_untitled;
        self.next_untitled += 1;

        let doc = Document::new_untitled(id, number, language);
        self.documents.push(doc);
        self.active_index = Some(self.documents.len().saturating_sub(1));
        self.touch_mru(id);
        id
    }

    /// Opens a pre-populated scratch buffer (useful for sample/demo tabs) and makes it active.
    pub fn open_scratch(
        &mut self,
        name: impl Into<String>,
        language: LanguageId,
        content: &str,
    ) -> DocumentId {
        let id = self.allocate_id();
        let doc = Document::new_scratch(id, name, language, content);
        self.documents.push(doc);
        self.active_index = Some(self.documents.len().saturating_sub(1));
        self.touch_mru(id);
        id
    }

    /// Opens a file from disk, or focuses its existing tab if already open.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if loading the file fails.
    pub fn open_file(&mut self, path: PathBuf) -> Result<OpenOutcome, CoreError> {
        let normalized = normalize_path(&path);
        if let Some((idx, existing_id)) = self
            .documents
            .iter()
            .enumerate()
            .find(|(_, doc)| doc.path().is_some_and(|p| normalize_path(p) == normalized))
            .map(|(idx, doc)| (idx, doc.id()))
        {
            self.active_index = Some(idx);
            self.touch_mru(existing_id);
            return Ok(OpenOutcome::FocusedExisting(existing_id));
        }

        let id = self.allocate_id();
        let doc = Document::from_file(id, path)?;
        self.documents.push(doc);
        self.active_index = Some(self.documents.len().saturating_sub(1));
        self.touch_mru(id);
        Ok(OpenOutcome::Opened(id))
    }

    /// Inserts an already-loaded [`Document`] (e.g., loaded on a background thread) or focuses
    /// an existing tab matching its path.
    pub fn register_loaded_document(&mut self, mut doc: Document) -> OpenOutcome {
        if let Some(path) = doc.path() {
            let normalized = normalize_path(path);
            if let Some((idx, existing_id)) = self
                .documents
                .iter()
                .enumerate()
                .find(|(_, open)| open.path().is_some_and(|p| normalize_path(p) == normalized))
                .map(|(idx, open)| (idx, open.id()))
            {
                self.active_index = Some(idx);
                self.touch_mru(existing_id);
                return OpenOutcome::FocusedExisting(existing_id);
            }
        }

        let id = self.allocate_id();
        doc.set_id(id);
        self.documents.push(doc);
        self.active_index = Some(self.documents.len().saturating_sub(1));
        self.touch_mru(id);
        OpenOutcome::Opened(id)
    }

    /// Returns all currently open documents in tab order.
    pub fn documents(&self) -> &[Document] {
        &self.documents
    }

    /// Returns all open documents ordered by most-recently-used first.
    pub fn recent_documents(&self) -> Vec<&Document> {
        let mut ordered = Vec::with_capacity(self.documents.len());
        for &id in &self.mru {
            if let Some(doc) = self.document(id) {
                ordered.push(doc);
            }
        }
        for doc in &self.documents {
            if !self.mru.contains(&doc.id()) {
                ordered.push(doc);
            }
        }
        ordered
    }

    /// Returns the index of the active tab, if any.
    pub const fn active_index(&self) -> Option<usize> {
        self.active_index
    }

    /// Returns the active document, if any tab is open.
    pub fn active_document(&self) -> Option<&Document> {
        self.active_index.and_then(|idx| self.documents.get(idx))
    }

    /// Returns a mutable reference to the active document, if any tab is open.
    pub fn active_document_mut(&mut self) -> Option<&mut Document> {
        self.active_index
            .and_then(|idx| self.documents.get_mut(idx))
    }

    /// Looks up a document by its [`DocumentId`].
    pub fn document(&self, id: DocumentId) -> Option<&Document> {
        self.documents.iter().find(|doc| doc.id() == id)
    }

    /// Returns the id of an already-open document whose path matches `path`, if any.
    pub fn document_id_for_path(&self, path: &Path) -> Option<DocumentId> {
        let normalized = normalize_path(path);
        self.documents.iter().find_map(|doc| {
            doc.path()
                .filter(|open| normalize_path(open) == normalized)
                .map(|_| doc.id())
        })
    }

    /// Looks up a mutable document by its [`DocumentId`].
    pub fn document_mut(&mut self, id: DocumentId) -> Option<&mut Document> {
        self.documents.iter_mut().find(|doc| doc.id() == id)
    }

    /// Selects the tab matching `id`, returning `true` if found.
    pub fn select_by_id(&mut self, id: DocumentId) -> bool {
        if let Some(idx) = self.documents.iter().position(|doc| doc.id() == id) {
            self.active_index = Some(idx);
            self.touch_mru(id);
            true
        } else {
            false
        }
    }

    /// Selects the tab at `index`, returning `true` if in bounds.
    pub fn select_index(&mut self, index: usize) -> bool {
        if let Some(id) = self.documents.get(index).map(Document::id) {
            self.active_index = Some(index);
            self.touch_mru(id);
            true
        } else {
            false
        }
    }

    /// Advances to the next tab (wrapping around).
    pub fn next_tab(&mut self) {
        if self.documents.is_empty() {
            return;
        }
        let current = self.active_index.unwrap_or(0);
        let next = (current + 1) % self.documents.len();
        self.active_index = Some(next);
        if let Some(id) = self.documents.get(next).map(Document::id) {
            self.touch_mru(id);
        }
    }

    /// Moves to the previous tab (wrapping around).
    pub fn prev_tab(&mut self) {
        if self.documents.is_empty() {
            return;
        }
        let current = self.active_index.unwrap_or(0);
        let prev = if current == 0 {
            self.documents.len().saturating_sub(1)
        } else {
            current.saturating_sub(1)
        };
        self.active_index = Some(prev);
        if let Some(id) = self.documents.get(prev).map(Document::id) {
            self.touch_mru(id);
        }
    }

    /// Closes the tab matching `id` and adjusts active focus cleanly.
    pub fn close_by_id(&mut self, id: DocumentId) -> Option<Document> {
        let pos = self.documents.iter().position(|doc| doc.id() == id)?;
        let removed = self.documents.remove(pos);
        self.mru.retain(|&existing| existing != id);

        if self.documents.is_empty() {
            self.active_index = None;
        } else if let Some(active) = self.active_index {
            if pos < active {
                self.active_index = Some(active.saturating_sub(1));
            } else if active >= self.documents.len() {
                self.active_index = Some(self.documents.len().saturating_sub(1));
            }
        }
        if let Some(active_id) = self.active_document().map(Document::id) {
            self.touch_mru(active_id);
        }

        Some(removed)
    }

    /// Records a closed document onto the reopen stack (ignoring empty untitled buffers).
    pub fn record_closed_tab(&mut self, doc: &Document) {
        let entry = if let Some(path) = doc.path() {
            let normalized = normalize_path(path);
            self.closed_history.retain(|existing| {
                existing
                    .path
                    .as_deref()
                    .is_none_or(|p| normalize_path(p) != normalized)
            });
            ClosedTabEntry {
                path: Some(path.to_path_buf()),
                title: doc.display_name(),
                language: doc.language(),
                content: None,
            }
        } else {
            let text = doc.text();
            if text.is_empty() {
                return;
            }
            ClosedTabEntry {
                path: None,
                title: doc.display_name(),
                language: doc.language(),
                content: Some(text),
            }
        };

        self.closed_history.push(entry);
        if self.closed_history.len() > MAX_CLOSED_TAB_HISTORY {
            let overflow = self.closed_history.len() - MAX_CLOSED_TAB_HISTORY;
            self.closed_history.drain(0..overflow);
        }
    }

    /// Pops the most recently closed tab entry, if any.
    pub fn pop_closed_tab(&mut self) -> Option<ClosedTabEntry> {
        self.closed_history.pop()
    }

    /// Returns how many recently closed tabs can be reopened.
    pub const fn closed_tab_count(&self) -> usize {
        self.closed_history.len()
    }

    /// Drops every open document and active selection.
    ///
    /// Keeps id / untitled counters so later tabs stay unique across workspace switches.
    pub fn clear(&mut self) {
        self.documents.clear();
        self.active_index = None;
        self.mru.clear();
        self.closed_history.clear();
    }

    /// Returns `true` if any open document has unsaved edits.
    pub fn has_unsaved_changes(&self) -> bool {
        self.documents.iter().any(Document::is_dirty)
    }

    /// Updates paths of any open documents affected by renaming `from` to `to` (both exact file
    /// renames and files nested inside a renamed directory). Returns updated `(id, language)` pairs.
    pub fn update_paths_after_rename(
        &mut self,
        from: &Path,
        to: &Path,
    ) -> Vec<(DocumentId, LanguageId)> {
        let mut updated = Vec::new();
        for doc in &mut self.documents {
            let Some(current) = doc.path() else {
                continue;
            };
            let next_path = if current == from {
                Some(to.to_path_buf())
            } else if let Ok(suffix) = current.strip_prefix(from) {
                Some(to.join(suffix))
            } else {
                None
            };
            if let Some(new_path) = next_path {
                doc.rebind_path(new_path);
                updated.push((doc.id(), doc.language()));
            }
        }
        updated
    }

    /// Returns IDs of all open documents matching `target` or located inside directory `target`.
    pub fn documents_under_path(&self, target: &Path) -> Vec<DocumentId> {
        self.documents
            .iter()
            .filter(|doc| {
                doc.path()
                    .is_some_and(|path| path == target || path.starts_with(target))
            })
            .map(Document::id)
            .collect()
    }
}

fn normalize_path(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use tempfile::tempdir;

    use super::{OpenOutcome, TabManager};
    use crate::{Document, LanguageId};

    #[test]
    fn opening_same_file_twice_focuses_existing_tab() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let path_a = dir.path().join("a.rs");
        let path_b = dir.path().join("b.ts");
        fs::write(&path_a, "fn a() {}\n")?;
        fs::write(&path_b, "export const b = 1;\n")?;

        let mut tabs = TabManager::new();
        let OpenOutcome::Opened(id_a) = tabs.open_file(path_a.clone())? else {
            return Err("expected Opened for a.rs".into());
        };
        let OpenOutcome::Opened(_id_b) = tabs.open_file(path_b)? else {
            return Err("expected Opened for b.ts".into());
        };
        assert_eq!(tabs.documents().len(), 2);
        assert_eq!(tabs.active_index(), Some(1));

        let outcome = tabs.open_file(path_a.clone())?;
        assert_eq!(outcome, OpenOutcome::FocusedExisting(id_a));
        assert_eq!(tabs.documents().len(), 2);
        assert_eq!(tabs.active_index(), Some(0));
        assert_eq!(tabs.document_id_for_path(&path_a), Some(id_a));
        assert_eq!(
            tabs.document_id_for_path(&dir.path().join("missing.rs")),
            None
        );
        Ok(())
    }

    #[test]
    fn clear_drops_all_tabs_but_keeps_id_counters() {
        let mut tabs = TabManager::new();
        let first = tabs.new_untitled(LanguageId::Rust);
        let _second = tabs.new_untitled(LanguageId::TypeScript);
        assert_eq!(tabs.documents().len(), 2);
        assert!(tabs.active_index().is_some());

        tabs.clear();
        assert!(tabs.documents().is_empty());
        assert_eq!(tabs.active_index(), None);
        assert!(tabs.recent_documents().is_empty());

        let next = tabs.new_untitled(LanguageId::Markdown);
        assert_ne!(next, first);
        assert_eq!(tabs.documents().len(), 1);
        assert_eq!(tabs.active_index(), Some(0));
    }

    #[test]
    fn closing_tabs_preserves_valid_active_index() {
        let mut tabs = TabManager::new();
        let id1 = tabs.new_untitled(LanguageId::Rust);
        let id2 = tabs.new_untitled(LanguageId::Php);
        let id3 = tabs.new_untitled(LanguageId::TypeScript);
        assert_eq!(tabs.active_index(), Some(2));

        // Close middle tab while last tab is active -> active shifts left to remain on id3.
        assert!(tabs.close_by_id(id2).is_some());
        assert_eq!(tabs.active_document().map(Document::id), Some(id3));

        // Close active last tab -> falls back to id1.
        assert!(tabs.close_by_id(id3).is_some());
        assert_eq!(tabs.active_document().map(Document::id), Some(id1));

        // Close remaining tab -> None.
        assert!(tabs.close_by_id(id1).is_some());
        assert!(tabs.active_document().is_none());
    }

    #[test]
    fn next_and_prev_wrap_cleanly() {
        let mut tabs = TabManager::new();
        let id1 = tabs.new_untitled(LanguageId::Rust);
        let id2 = tabs.new_untitled(LanguageId::Python);

        assert_eq!(tabs.active_document().map(Document::id), Some(id2));
        tabs.next_tab();
        assert_eq!(tabs.active_document().map(Document::id), Some(id1));
        tabs.prev_tab();
        assert_eq!(tabs.active_document().map(Document::id), Some(id2));
    }

    #[test]
    fn rename_and_delete_helpers_track_files_and_parent_directories() -> Result<(), Box<dyn Error>>
    {
        let dir = tempdir()?;
        let sub = dir.path().join("src");
        fs::create_dir_all(&sub)?;
        let file_a = sub.join("alpha.rs");
        let file_b = dir.path().join("readme.md");
        fs::write(&file_a, "fn alpha() {}\n")?;
        fs::write(&file_b, "# Hello\n")?;

        let mut tabs = TabManager::new();
        let OpenOutcome::Opened(id_a) = tabs.open_file(file_a.clone())? else {
            return Err("expected Opened for alpha.rs".into());
        };
        let OpenOutcome::Opened(id_b) = tabs.open_file(file_b)? else {
            return Err("expected Opened for readme.md".into());
        };

        // Rename single file changing extension updates language & path while preserving dirty flag.
        if let Some(doc) = tabs.document_mut(id_a) {
            doc.sync_content("export const a = 1;\n");
        }
        let renamed_file = sub.join("alpha.ts");
        let updated = tabs.update_paths_after_rename(&file_a, &renamed_file);
        assert_eq!(updated, vec![(id_a, LanguageId::TypeScript)]);
        let doc_a = tabs.document(id_a).ok_or("missing doc_a")?;
        assert_eq!(doc_a.path(), Some(renamed_file.as_path()));
        assert!(doc_a.is_dirty());

        // Rename parent folder updates nested file paths without touching siblings.
        let renamed_sub = dir.path().join("lib");
        let updated_dir = tabs.update_paths_after_rename(&sub, &renamed_sub);
        assert_eq!(updated_dir, vec![(id_a, LanguageId::TypeScript)]);
        let expected_nested = renamed_sub.join("alpha.ts");
        assert_eq!(
            tabs.document(id_a).and_then(Document::path),
            Some(expected_nested.as_path())
        );

        assert_eq!(tabs.documents_under_path(&renamed_sub), vec![id_a]);
        assert!(!tabs.documents_under_path(&renamed_sub).contains(&id_b));
        Ok(())
    }

    #[test]
    fn recent_documents_tracks_most_recently_used_order() {
        let mut tabs = TabManager::new();
        let id1 = tabs.new_untitled(LanguageId::Rust);
        let id2 = tabs.new_untitled(LanguageId::TypeScript);
        let id3 = tabs.new_untitled(LanguageId::Markdown);

        let ids = |t: &TabManager| {
            t.recent_documents()
                .into_iter()
                .map(Document::id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&tabs), vec![id3, id2, id1]);

        assert!(tabs.select_by_id(id1));
        assert_eq!(ids(&tabs), vec![id1, id3, id2]);

        assert!(tabs.close_by_id(id3).is_some());
        assert_eq!(ids(&tabs), vec![id1, id2]);
    }

    #[test]
    fn closed_tab_history_tracks_files_and_non_empty_untitled_lifo() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let a = dir.path().join("a.php");
        let b = dir.path().join("b.rs");
        fs::write(&a, "<?php\n")?;
        fs::write(&b, "fn main() {}\n")?;

        let mut tabs = TabManager::new();
        let OpenOutcome::Opened(id_a) = tabs.open_file(a.clone())? else {
            return Err("expected Opened for a.php".into());
        };
        let OpenOutcome::Opened(id_b) = tabs.open_file(b.clone())? else {
            return Err("expected Opened for b.rs".into());
        };
        let empty_untitled = tabs.new_untitled(LanguageId::PlainText);
        let filled_untitled = tabs.new_untitled(LanguageId::Php);
        if let Some(doc) = tabs.document_mut(filled_untitled) {
            doc.sync_content("<?php echo 1;");
        }

        for id in [id_a, empty_untitled, id_b, filled_untitled] {
            if let Some(doc) = tabs.close_by_id(id) {
                tabs.record_closed_tab(&doc);
            }
        }
        // Re-recording the same file deduplicates and moves it to the top.
        let OpenOutcome::Opened(id_a2) = tabs.open_file(a.clone())? else {
            return Err("expected Opened for a.php retry".into());
        };
        if let Some(doc) = tabs.close_by_id(id_a2) {
            tabs.record_closed_tab(&doc);
        }

        // Empty untitled was ignored; a.php was deduplicated to the top.
        assert_eq!(tabs.closed_tab_count(), 3);
        let top = tabs.pop_closed_tab().ok_or("missing top entry")?;
        assert_eq!(top.path.as_deref(), Some(a.as_path()));
        let second = tabs.pop_closed_tab().ok_or("missing second entry")?;
        assert_eq!(second.path, None);
        assert_eq!(second.content.as_deref(), Some("<?php echo 1;"));
        assert_eq!(second.language, LanguageId::Php);
        let third = tabs.pop_closed_tab().ok_or("missing third entry")?;
        assert_eq!(third.path.as_deref(), Some(b.as_path()));
        assert!(tabs.pop_closed_tab().is_none());
        Ok(())
    }
}
