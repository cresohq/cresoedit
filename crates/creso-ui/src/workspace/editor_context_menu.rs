//! Right-click menu of text editors: path-with-line items on the gutter, Open Markdown Preview
//! for Markdown, and the editor's default items everywhere else.

use creso_core::{Document, DocumentId, PaneId};
use creso_kit::WeakEntity;
use creso_kit::component::input::{Editor, InputHit, InputHitArea, default_context_menu};
use creso_kit::component::native_menu::NativeMenu;

use super::CresoWorkspace;
use super::extensions::command_menus::add_editor_commands;
use super::markdown_preview::markdown_editor_menu;
use super::path_clipboard::CopyPathWithLine;

/// Zero-based buffer row of a right-click on the gutter, `None` for the text or no row.
pub(crate) fn gutter_row(hit: Option<InputHit>) -> Option<usize> {
    match hit? {
        InputHit {
            area: InputHitArea::Gutter { .. },
            row,
            ..
        } => row,
        _ => None,
    }
}

/// Labels and actions of the gutter menu for zero-based buffer row `row` of `doc_id`.
fn gutter_path_items(doc_id: DocumentId, row: usize) -> [(&'static str, CopyPathWithLine); 2] {
    let line = row.saturating_add(1);
    [
        (
            tr!("workspace.editor_context_menu.copy_path_with_line"),
            CopyPathWithLine {
                doc_id,
                line,
                relative: false,
            },
        ),
        (
            tr!("workspace.editor_context_menu.copy_relative_path_with_line"),
            CopyPathWithLine {
                doc_id,
                line,
                relative: true,
            },
        ),
    ]
}

/// The gutter menu; its items are disabled for a buffer without a file (`has_path == false`).
fn gutter_path_menu(
    menu: NativeMenu,
    doc_id: DocumentId,
    row: usize,
    has_path: bool,
) -> NativeMenu {
    gutter_path_items(doc_id, row)
        .into_iter()
        .fold(menu, |menu, (label, action)| {
            menu.menu_with_disabled(label, !has_path, Box::new(action))
        })
}

/// `editor` with the right-click menu of `doc_id`'s editor in `pane_id`.
///
/// The menu is built only when it opens: rendering just captures the document's ids.
pub(crate) fn with_editor_context_menu(
    workspace: &CresoWorkspace,
    editor: Editor,
    pane_id: PaneId,
    doc_id: DocumentId,
    handle: WeakEntity<CresoWorkspace>,
) -> Editor {
    let Some(slot) = workspace.editors.get(&doc_id) else {
        return editor;
    };
    let has_path = workspace
        .tabs
        .document(doc_id)
        .and_then(Document::path)
        .is_some();
    let markdown_preview = workspace.markdown_preview_action(pane_id, doc_id);
    // Weak: the editor keeps this menu, so a strong handle would keep a closed editor for good.
    let state = slot.state.downgrade();
    editor.context_menu(move |menu, _, cx| {
        let Some(state) = state.upgrade() else {
            return menu;
        };
        let state = state.read(cx);
        if let Some(row) = gutter_row(state.context_menu_hit()) {
            return gutter_path_menu(menu, doc_id, row, has_path);
        }
        let menu = if let Some(preview) = markdown_preview.clone() {
            markdown_editor_menu(menu, state, preview)
        } else {
            default_context_menu(menu, state.context_menu_capabilities())
        };
        // Read when the menu opens, so rendering the editor does no extension work.
        let range = state.selected_range();
        match handle.upgrade() {
            Some(workspace) => {
                let ws = workspace.read(cx);
                let menu = crate::language_tools::fixes::add_fix_items(ws, menu, doc_id, &range);
                let menu = crate::language_tools::navigation::add_menu_items(ws, menu, doc_id);
                add_editor_commands(ws, menu, doc_id, !range.is_empty())
            }
            None => menu,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gutter_items_copy_the_one_based_line_of_the_row() {
        let doc_id = DocumentId::new(7);
        let [(absolute_label, absolute), (relative_label, relative)] = gutter_path_items(doc_id, 0);
        assert_eq!(absolute_label, "Copy Path with Line");
        assert_eq!(relative_label, "Copy Relative Path with Line");
        assert_eq!(
            absolute,
            CopyPathWithLine {
                doc_id,
                line: 1,
                relative: false
            }
        );
        assert_eq!(
            relative,
            CopyPathWithLine {
                doc_id,
                line: 1,
                relative: true
            }
        );
        let [(_, later), _] = gutter_path_items(doc_id, 41);
        assert_eq!(later.line, 42);
    }
}
