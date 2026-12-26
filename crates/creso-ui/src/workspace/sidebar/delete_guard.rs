//! Keeps the unsaved edits of open tabs when the Explorer deletes their file or a parent folder.
//! GPUI-free.
//!
//! Before a delete, tabs with unsaved edits under the deleted entries get a Save or Discard
//! answer ([`unsaved_under`]). While the delete runs on the background executor, the user can keep
//! typing: [`DeleteBaseline`] remembers every affected tab's text at the start, and after the
//! delete only the tabs nobody edited since are closed. The rest stay open as unsaved tabs whose
//! file is missing on disk, so no text is lost.

use std::collections::HashMap;
use std::path::PathBuf;

use creso_core::{Document, DocumentId, DocumentTextSnapshot, TabManager};

/// Whether `doc` is `target` itself or lies inside the folder `target`.
fn lies_under(doc: &Document, targets: &[PathBuf]) -> bool {
    doc.path()
        .is_some_and(|path| targets.iter().any(|target| path.starts_with(target)))
}

/// The open tabs under `targets` whose unsaved edits a delete would drop, in tab order.
/// `is_preview` tabs show another tab's text and are skipped.
pub(super) fn unsaved_under(
    tabs: &TabManager,
    targets: &[PathBuf],
    is_preview: impl Fn(DocumentId) -> bool,
) -> Vec<DocumentId> {
    tabs.documents()
        .iter()
        .filter(|doc| doc.is_dirty() && !is_preview(doc.id()) && lies_under(doc, targets))
        .map(Document::id)
        .collect()
}

/// A tab under a deleted entry when the delete started: its text and whether it was unsaved.
#[derive(Debug, Clone)]
struct TabAtStart {
    text: DocumentTextSnapshot,
    dirty: bool,
}

/// The tabs under the entries of a delete, as they were when it started.
#[derive(Debug, Clone, Default)]
pub(super) struct DeleteBaseline {
    tabs: HashMap<DocumentId, TabAtStart>,
}

/// What happens to the open tabs under the deleted entries.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct TabsAfterDelete {
    /// Tabs to close: unchanged since the delete started, or without unsaved edits.
    pub(super) close: Vec<DocumentId>,
    /// Tabs edited while the delete ran: they stay open with their unsaved text.
    pub(super) keep: Vec<DocumentId>,
}

impl DeleteBaseline {
    /// Remembers every open tab under `targets`. O(1) per tab: the text is shared.
    pub(super) fn capture(tabs: &TabManager, targets: &[PathBuf]) -> Self {
        let tabs = tabs
            .documents()
            .iter()
            .filter(|doc| lies_under(doc, targets))
            .map(|doc| {
                let start = TabAtStart {
                    text: doc.text_snapshot(),
                    dirty: doc.is_dirty(),
                };
                (doc.id(), start)
            })
            .collect();
        Self { tabs }
    }

    /// Splits the open tabs under `deleted` into those to close and those to keep. A tab is kept
    /// when it has unsaved edits made after the delete started: it was saved then and is unsaved
    /// now, its text changed, or it was opened during the delete.
    pub(super) fn tabs_after_delete(
        &self,
        tabs: &TabManager,
        deleted: &[PathBuf],
    ) -> TabsAfterDelete {
        let mut outcome = TabsAfterDelete::default();
        for doc in tabs
            .documents()
            .iter()
            .filter(|doc| lies_under(doc, deleted))
        {
            let edited_since = doc.is_dirty()
                && self
                    .tabs
                    .get(&doc.id())
                    .is_none_or(|start| !start.dirty || start.text != doc.text_snapshot());
            if edited_since {
                outcome.keep.push(doc.id());
            } else {
                outcome.close.push(doc.id());
            }
        }
        outcome
    }
}

/// Status line after a delete of `count` entries that kept `kept` edited tabs open.
pub(super) fn deleted_message(count: usize, kept: usize) -> String {
    let deleted = tr_n!("explorer.delete_guard.deleted_items", count);
    match kept {
        0 => deleted,
        1 => tr!(
            "explorer.delete_guard.a_tab_edited_meanwhile_stays_open",
            deleted
        ),
        _ => {
            tr!(
                "explorer.delete_guard.tabs_edited_meanwhile_stay_open_with",
                deleted,
                kept
            )
        }
    }
}

#[cfg(test)]
mod tests;
