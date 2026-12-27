//! Status bar encoding menu: the Reopen with Encoding and Save with Encoding actions and the
//! menu that offers them. The workspace handles the actions in `editor_commands.rs`.

use creso_core::{DocumentId, ENCODING_CHOICES, TextEncoding};
use gpui_kit::Action;
use gpui_kit::component::native_menu::NativeMenu;

/// Reads the tab's file again in `encoding`, discarding unsaved changes after asking.
#[derive(Action, Clone, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub(super) struct ReopenWithEncoding {
    pub(super) doc_id: DocumentId,
    pub(super) encoding: TextEncoding,
}

/// Saves the tab in `encoding`; the tab keeps that encoding once the save succeeded.
#[derive(Action, Clone, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub(super) struct SaveWithEncoding {
    pub(super) doc_id: DocumentId,
    pub(super) encoding: TextEncoding,
}

/// The menu for a text tab in `current`: Reopen with Encoding (only for a file on disk) and
/// Save with Encoding, each listing every supported encoding with the current one checked.
pub(super) fn encoding_menu(
    doc_id: DocumentId,
    current: TextEncoding,
    on_disk: bool,
) -> NativeMenu {
    let current = current.choice();
    let mut reopen = NativeMenu::new();
    let mut save = NativeMenu::new();
    for encoding in ENCODING_CHOICES {
        let checked = encoding == current;
        reopen = reopen.menu_with_check(
            encoding.label(),
            checked,
            Box::new(ReopenWithEncoding { doc_id, encoding }),
        );
        save = save.menu_with_check(
            encoding.label(),
            checked,
            Box::new(SaveWithEncoding { doc_id, encoding }),
        );
    }
    let menu = if on_disk {
        NativeMenu::new().submenu(tr!("workspace.encoding_menu.reopen_with_encoding"), reopen)
    } else {
        NativeMenu::new()
    };
    menu.submenu(tr!("workspace.encoding_menu.save_with_encoding"), save)
}
