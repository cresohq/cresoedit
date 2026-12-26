//! **Open With** in the Explorer and tab context menus: the extension editors that open the
//! file, and the text editor. Shown only while an extension offers editors.

use std::path::{Path, PathBuf};

use creso_core::{Document, DocumentId};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{Action, Context, Window};

use super::EditorChoice;
use crate::workspace::CresoWorkspace;

/// Opens the context menu's file with an extension editor.
#[derive(Action, Clone, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub(crate) struct OpenWithEditor {
    pub(crate) choice: EditorChoice,
}

/// Opens the context menu's file in the text editor, even when an extension opens it by
/// default.
#[derive(Action, Clone, PartialEq, Eq, Default)]
#[action(namespace = creso, no_json)]
pub(crate) struct OpenWithTextEditor;

/// Adds the **Open With** submenu for `path`. Nothing without an extension editor for it.
pub(crate) fn add_open_with(ws: &CresoWorkspace, path: &Path, menu: NativeMenu) -> NativeMenu {
    if creso_ssh::is_remote(path) {
        return menu;
    }
    let choices = ws.extensions.custom_editors.offered_for(path);
    if choices.is_empty() {
        return menu;
    }
    let submenu = choices.into_iter().fold(
        NativeMenu::new().menu(
            tr!("extensions.menu.text_editor"),
            Box::new(OpenWithTextEditor),
        ),
        |submenu, choice| {
            let title = choice.title.clone();
            submenu.menu(title, Box::new(OpenWithEditor { choice }))
        },
    );
    menu.submenu(tr!("extensions.menu.open_with"), submenu)
}

pub(crate) fn on_open_with_editor(
    ws: &mut CresoWorkspace,
    action: &OpenWithEditor,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(path) = ws.context_menu_path() else {
        return;
    };
    super::workspace::open_with(ws, path, action.choice.clone(), window, cx);
}

pub(crate) fn on_open_with_text_editor(
    ws: &mut CresoWorkspace,
    _: &OpenWithTextEditor,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(path) = ws.context_menu_path() else {
        return;
    };
    if let Some(open) = ws.tabs.document_id_for_path(&path) {
        let Some(doc) = ws.tabs.document(open) else {
            return;
        };
        if !doc.is_custom() {
            if super::text_tabs::request_text(ws, open, window, cx) {
                return;
            }
            ws.preview_file(path, true, None, window, cx);
            return;
        }
        if doc.is_dirty() {
            let name = doc.display_name();
            ws.set_error(tr!("extensions.menu.save_or_revert_the_changes_in", name));
            cx.notify();
            return;
        }
        ws.force_close_tab(open, window, cx);
    }
    load_text_tab(path, window, cx);
}

/// Opens `path` as a text tab of the focused pane, past any default extension editor.
fn load_text_tab(path: PathBuf, window: &Window, cx: &Context<'_, CresoWorkspace>) {
    cx.spawn_in(window, async move |this, cx| {
        let loaded = cx
            .background_executor()
            .spawn(async move { Document::from_file(DocumentId::new(0), path) })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            match loaded {
                Ok(doc) => {
                    let id = ws.register_doc_in_focused_pane(doc, true, false, window, cx);
                    super::text_tabs::request_text(ws, id, window, cx);
                    ws.update_window_title(window, cx);
                }
                Err(error) => ws.set_error(tr!("extensions.menu.could_not_open_as_text", error)),
            }
            cx.notify();
        });
    })
    .detach();
}
