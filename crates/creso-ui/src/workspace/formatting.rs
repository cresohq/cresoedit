//! Run document formatting off the UI thread and apply it as one editor edit.

use creso_core::{Document, TextEdit, compute_minimal_edit, formatter::format_document};
use gpui_kit::component::input::{EditorState, RopeExt as _};
use gpui_kit::{Context, Focusable as _, Window};

use super::CresoWorkspace;
use crate::actions::FormatDocument;

impl CresoWorkspace {
    pub(super) fn on_format_document(
        &mut self,
        _: &FormatDocument,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.modal.active.is_some() {
            return;
        }
        let Some(doc) = self.active_focused_document() else {
            return;
        };
        let (doc_id, language, path) =
            (doc.id(), doc.language(), doc.path().map(ToOwned::to_owned));
        let installed = self.language_installed(language);
        let Some(slot) = self.editors.get_mut(&doc_id) else {
            return;
        };
        let editor = slot.state.read(cx);
        if slot.formatting || !editor.focus_handle(cx).is_focused(window) {
            return;
        }
        if !installed {
            self.set_info(format!(
                "Install {} from Settings → Languages to format this file",
                language.display_name()
            ));
            cx.notify();
            return;
        }
        let snapshot = editor.text().clone();
        let editor = slot.state.clone();
        let project_root = self
            .explorer
            .tree
            .as_ref()
            .map(|index| index.root_path.clone());
        slot.formatting = true;

        cx.spawn_in(window, async move |this, cx| {
            let ((snapshot, path), result) = cx
                .background_executor()
                .spawn(async move {
                    let source = snapshot.to_string();
                    let result = format_document(
                        language,
                        path.as_deref(),
                        project_root.as_deref(),
                        &source,
                    )
                    .map(|formatted| compute_minimal_edit(&source, &formatted));
                    ((snapshot, path), result)
                })
                .await;

            let _ = this.update_in(cx, |workspace, window, cx| {
                let Some(slot) = workspace.editors.get_mut(&doc_id) else {
                    return;
                };
                if slot.state != editor {
                    return;
                }
                slot.formatting = false;
                let current = workspace.tabs.document(doc_id);
                let unchanged = current
                    .is_some_and(|doc| doc.language() == language && doc.path() == path.as_deref())
                    && editor.read(cx).text() == &snapshot;
                let active = workspace.active_focused_document().map(Document::id) == Some(doc_id);
                if !unchanged {
                    if active {
                        workspace.set_info("Formatting skipped because the document changed.");
                        cx.notify();
                    }
                    return;
                }
                match result {
                    Ok(Some(edit)) => {
                        editor.update(cx, |editor, cx| {
                            replace_preserving_selection(editor, edit, window, cx);
                        });
                        if active {
                            workspace.set_info("Formatted document");
                        }
                    }
                    Ok(None) if active => workspace.set_info("Document is already formatted"),
                    Err(err) if active => {
                        workspace.report_error(crate::user_error::ErrorDomain::Io, &err);
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// Applies `edit` as one undo step and restores the selection at the same line and column.
pub(in crate::workspace) fn replace_preserving_selection(
    editor: &mut EditorState,
    edit: TextEdit,
    window: &mut Window,
    cx: &mut Context<'_, EditorState>,
) {
    let selection = editor.selected_range();
    let start = editor.text().offset_to_position(selection.start);
    let end = editor.text().offset_to_position(selection.end);
    let reversed = editor.is_selection_reversed();
    editor.set_selected_range(edit.byte_range, cx);
    editor.replace(edit.replacement, window, cx);
    let start = editor.text().position_to_offset(&start);
    let end = editor.text().position_to_offset(&end);
    editor.set_selected_range_with_direction(start..end, reversed, cx);
}
