//! Pure Rust tab session management (open documents, deduplication, active focus).

use std::path::{Path, PathBuf};

use crate::{CoreError, Document, DocumentId, FileView, LanguageId};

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
    /// Caret and scroll position of a file-backed tab when it closed.
    pub view: Option<FileView>,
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

        if doc.path().is_none() {
            self.reserve_untitled_number(&doc.display_name());
        }
        let id = self.allocate_id();
        doc.set_id(id);
        self.documents.push(doc);
        self.active_index = Some(self.documents.len().saturating_sub(1));
        self.touch_mru(id);
        OpenOutcome::Opened(id)
    }

    /// Makes sure later untitled tabs do not reuse `name` when it is an `Untitled-N` name (an
    /// untitled tab brought back from a backup keeps its name).
    fn reserve_untitled_number(&mut self, name: &str) {
        let number = name
            .strip_prefix("Untitled-")
            .and_then(|number| number.parse::<usize>().ok());
        if let Some(number) = number
            && number >= self.next_untitled
        {
            self.next_untitled = number.saturating_add(1);
        }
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

    /// Records a closed document onto the reopen stack (ignoring empty untitled buffers), with
    /// the caret and scroll position `view` of a file-backed tab.
    pub fn record_closed_tab(&mut self, doc: &Document, view: Option<FileView>) {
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
                view,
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
                view: None,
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

    /// Paths of recently closed file tabs, most recently closed first.
    pub fn recently_closed_paths(&self) -> impl Iterator<Item = &Path> {
        self.closed_history
            .iter()
            .rev()
            .filter_map(|entry| entry.path.as_deref())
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
mod tests;
