//! Keeps a document of an extension (such as a Joplin note) current in every window.
//!
//! These documents have no file to watch. So the window that saved one announces the saved text
//! and its new revision, and the other windows take both over into their own tab, unless that tab
//! has edits of its own. Nothing runs until a save succeeds.

use std::rc::{Rc, Weak};
use std::sync::Arc;

use creso_core::{Document, DocumentId, LineEnding};
use creso_kit::{App, Context, Global, Subscription, Window};

use super::ExtensionDocument;
use super::management::Change;
use crate::workspace::CresoWorkspace;

/// What a save sent to the extension. Edits typed while the save runs are not part of it.
pub(super) struct SentDocument {
    extension_id: String,
    item_id: String,
    /// `\n`-normalized, like the text of a [`Document`].
    text: Arc<str>,
    line_ending: LineEnding,
}

impl SentDocument {
    pub(super) fn new(source: &ExtensionDocument, text: Arc<str>, line_ending: LineEnding) -> Self {
        Self {
            extension_id: source.extension_id.clone(),
            item_id: source.item_id.clone(),
            text,
            line_ending,
        }
    }

    fn is_shown_by(&self, tab: &ExtensionDocument) -> bool {
        tab.extension_id == self.extension_id && tab.item_id == self.item_id
    }
}

struct SavedDocument {
    sent: SentDocument,
    revision: String,
}

/// The save being announced. Weak, so the text is freed once every window has seen it.
struct LatestSave(Weak<Update>);

enum Update {
    Text(SavedDocument),
    Sidebar(String, Change),
}

impl Global for LatestSave {}

/// Tells every window that the extension stored `sent` as `revision`.
pub(super) fn announce(sent: SentDocument, revision: String, cx: &mut App) {
    broadcast(Update::Text(SavedDocument { sent, revision }), cx);
}

pub(super) fn announce_change(provider: String, change: Change, cx: &mut App) {
    broadcast(Update::Sidebar(provider, change), cx);
}

fn broadcast(update: Update, cx: &mut App) {
    let saved = Rc::new(update);
    cx.set_global(LatestSave(Rc::downgrade(&saved)));
    // Effects run in order: the windows are notified first.
    cx.defer(move |_| drop(saved));
}

/// Updates this window's tab of a document that another window saved.
pub(in crate::workspace) fn watch_saved_documents(
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> Subscription {
    cx.observe_global_in::<LatestSave>(window, |ws, window, cx| {
        let latest = cx.try_global::<LatestSave>();
        if let Some(saved) = latest.and_then(|latest| latest.0.upgrade()) {
            match saved.as_ref() {
                Update::Text(doc) => show_saved_document(ws, doc, window, cx),
                Update::Sidebar(provider, change) => {
                    super::management::show_sidebar_change(ws, provider, change, window, cx);
                }
            }
        }
    })
}

fn show_saved_document(
    ws: &mut CresoWorkspace,
    saved: &SavedDocument,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(doc_id) = tab_showing(&saved.sent, &ws.extensions.documents) else {
        return;
    };
    // An edit may not have reached the document yet.
    ws.sync_editor_to_document(doc_id, cx);
    // Also true for the tab that was just saved: `finish_extension_save` completes that one.
    let saving = ws.saves.running.contains(&doc_id);
    let (Some(tab), Some(doc)) = (
        ws.extensions.documents.get_mut(&doc_id),
        ws.tabs.document_mut(doc_id),
    ) else {
        return;
    };
    match take_over(tab, doc, saving, saved) {
        TakeOver::Preserved | TakeOver::SameText => {}
        TakeOver::NewLineEnding => cx.notify(),
        TakeOver::NewText => {
            ws.show_document_text_from_disk(doc_id, window, cx);
            cx.notify();
        }
    }
}

fn tab_showing<'a>(
    sent: &SentDocument,
    tabs: impl IntoIterator<Item = (&'a DocumentId, &'a ExtensionDocument)>,
) -> Option<DocumentId> {
    tabs.into_iter()
        .find_map(|(id, tab)| sent.is_shown_by(tab).then_some(*id))
}

#[derive(Debug, PartialEq, Eq)]
enum TakeOver {
    /// The tab has edits or a save of its own. It keeps its old revision too, so that the
    /// extension still refuses to overwrite the other window's save.
    Preserved,
    SameText,
    NewLineEnding,
    NewText,
}

/// Takes the saved text and revision over into a tab without unsaved edits.
fn take_over(
    tab: &mut ExtensionDocument,
    doc: &mut Document,
    saving: bool,
    saved: &SavedDocument,
) -> TakeOver {
    if saving || doc.is_dirty() {
        return TakeOver::Preserved;
    }
    let SentDocument {
        text, line_ending, ..
    } = &saved.sent;
    tab.revision.clone_from(&saved.revision);
    let outcome = if *doc.rope() != **text {
        doc.sync_content(text);
        TakeOver::NewText
    } else if doc.line_ending() != *line_ending {
        TakeOver::NewLineEnding
    } else {
        return TakeOver::SameText;
    };
    doc.set_line_ending(*line_ending);
    doc.mark_saved_snapshot(doc.text_snapshot(), *line_ending, doc.encoding());
    outcome
}

#[cfg(all(test, unix))]
pub(crate) mod hooks;
#[cfg(test)]
mod tests;
