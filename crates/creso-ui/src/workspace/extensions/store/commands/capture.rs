//! What a command receives from the focused editor, and applying its edits to the same text.

use std::ops::Range;

use creso_core::{DocumentId, Rope};
use creso_extension_api::editors::Replacement;
use creso_extension_api::extension::document::MAX_DOCUMENT;
use creso_extensions::addons::EditorAccess;
use creso_extensions::editor_api::Document;
use creso_kit::{Context, EntityId, SharedString, Window};

use crate::workspace::CresoWorkspace;
use crate::workspace::EditorSlot;

const MAX_SELECTION_BYTES: usize = 32 * 1024;
const NO_PERMISSION: creso_i18n::Key = tr_key!("extensions.capture.this_add_on_does_not_have");
pub(super) const NOT_CAPTURED: creso_i18n::Key =
    tr_key!("extensions.capture.this_add_on_cannot_edit_the");

/// The focused editor when the command started, as far as the command may see it.
pub(super) struct Capture {
    access: EditorAccess,
    doc_id: DocumentId,
    editor_id: EntityId,
    revision: u64,
    range: Range<usize>,
    language: &'static str,
    /// The selected text, for access to the selection.
    selection: Option<String>,
    /// The whole text, for access to the document.
    text: Option<Rope>,
    path: Option<String>,
}

impl Capture {
    /// `None` for a command without access.
    ///
    /// # Errors
    /// A message for the user when no editor is open or there is too much text.
    pub(super) fn take(
        ws: &CresoWorkspace,
        access: EditorAccess,
        cx: &Context<'_, CresoWorkspace>,
    ) -> Result<Option<Self>, &'static str> {
        if access == EditorAccess::None {
            return Ok(None);
        }
        let doc_id = ws
            .active_focused_doc_id()
            .ok_or_else(|| tr!("extensions.capture.open_an_editor_to_run_this"))?;
        let (slot, document) = ws
            .editors
            .get(&doc_id)
            .zip(ws.tabs.document(doc_id))
            .ok_or_else(|| tr!("extensions.capture.open_an_editor_to_run_this"))?;
        let editor = slot.state.read(cx);
        let range = editor.selected_range();
        if access.reads_selection() && range.len() > MAX_SELECTION_BYTES {
            return Err(tr!("extensions.capture.select_less_text_to_run_this"));
        }
        if access.reads_document() && editor.text().len() > MAX_DOCUMENT {
            return Err(tr!("extensions.capture.the_file_is_too_large_for"));
        }
        Ok(Some(Self {
            access,
            doc_id,
            editor_id: slot.state.entity_id(),
            revision: slot.revision,
            selection: access
                .reads_selection()
                .then(|| editor.selected_text().to_string()),
            text: access.reads_document().then(|| editor.text().clone()),
            path: document
                .path()
                .map(|path| path.to_string_lossy().into_owned()),
            range,
            language: document.language().syntax_key(),
        }))
    }

    pub(super) const fn language(&self) -> &str {
        self.language
    }

    pub(super) fn selection(&self) -> Option<&str> {
        self.selection.as_deref()
    }

    /// The whole document. Copies the text, so call it off the UI thread.
    pub(super) fn document(&self) -> Option<Document> {
        let mut document = Document::new(
            self.language,
            self.text.as_ref()?.to_string(),
            self.range.clone(),
        );
        document.path.clone_from(&self.path);
        Some(document)
    }

    /// The editor, while it still shows the text the command received.
    fn editor<'a>(&self, ws: &'a CresoWorkspace) -> Result<&'a EditorSlot, &'static str> {
        if !self.access.edits_selection() {
            return Err(NO_PERMISSION.text());
        }
        ws.editors
            .get(&self.doc_id)
            .filter(|slot| {
                slot.revision == self.revision && slot.state.entity_id() == self.editor_id
            })
            .ok_or_else(|| tr!("extensions.capture.the_document_changed_while_the_add"))
    }

    pub(super) fn replace_selection(
        self,
        ws: &CresoWorkspace,
        text: String,
        window: &mut Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> Result<(), &'static str> {
        self.editor(ws)?.state.clone().update(cx, |editor, cx| {
            editor.set_selected_range(self.range, cx);
            editor.replace(SharedString::from(text), window, cx);
        });
        Ok(())
    }

    /// Applies checked edits as one undo step.
    pub(super) fn edit(
        self,
        ws: &CresoWorkspace,
        edits: Vec<Replacement>,
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> Result<(), &'static str> {
        let edits: Vec<_> = edits
            .into_iter()
            .map(|edit| (edit.range, edit.text))
            .collect();
        self.editor(ws)?.state.clone().update(cx, |editor, cx| {
            editor.apply_edits(&edits, window, cx);
            if let Some(selection) = selection {
                editor.set_selected_range(selection, cx);
            }
        });
        Ok(())
    }
}
