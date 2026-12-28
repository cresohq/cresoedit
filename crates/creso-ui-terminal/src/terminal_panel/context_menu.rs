//! Copy, Paste, and Clear in the terminal, from their keys and from the canvas's right-click
//! menu.
//!
//! A right-click goes to a program that reports the mouse; with `Shift` (or `Cmd` on macOS) it
//! opens this menu instead (see [`super::mouse_report::keeps_mouse_local`]).

use creso_kit::component::native_menu::NativeMenu;
use creso_kit::{ClipboardItem, Context, Pixels, Point, Window};
use tracing::warn;

use super::TerminalView;
use creso_ui_shared::actions::{TerminalClear, TerminalCopy, TerminalPaste};

/// Which items of the right-click menu can run (Clear always can).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MenuItems {
    pub(super) copy: bool,
    pub(super) paste: bool,
}

impl MenuItems {
    /// Copy needs selected text, Paste a program that takes input (not read-only output, not an
    /// ended session) and text on the clipboard.
    pub(super) const fn new(
        has_selection: bool,
        takes_input: bool,
        clipboard_has_text: bool,
    ) -> Self {
        Self {
            copy: has_selection,
            paste: takes_input && clipboard_has_text,
        }
    }
}

impl TerminalView {
    /// Shows Copy, Paste, and Clear at `position` for the active tab. The selection is kept.
    /// Shows nothing without a tab (or when the terminal could not start).
    pub(super) fn open_canvas_context_menu(
        &self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.active_tab().is_none() || self.error.is_some() {
            return;
        }
        let takes_input = self
            .writable_session()
            .is_some_and(|session| session.is_alive());
        // Only read when Paste could run at all.
        let clipboard_has_text = takes_input
            && cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .is_some_and(|text| !text.is_empty());
        let items = MenuItems::new(
            self.selected_text().is_some(),
            takes_input,
            clipboard_has_text,
        );
        NativeMenu::new()
            .menu_with_disabled(tr!("common.copy"), !items.copy, Box::new(TerminalCopy))
            .menu_with_disabled(tr!("common.paste"), !items.paste, Box::new(TerminalPaste))
            .separator()
            .menu(tr!("terminal.context_menu.clear"), Box::new(TerminalClear))
            .show(position, window, cx);
    }

    pub(super) fn on_terminal_copy(
        &mut self,
        _: &TerminalCopy,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.copy_selection(cx);
    }

    pub(super) fn on_terminal_paste(
        &mut self,
        _: &TerminalPaste,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.paste_clipboard(cx);
    }

    pub(super) fn on_terminal_clear(
        &mut self,
        _: &TerminalClear,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.clear_active_tab(cx);
    }

    /// Copies the selected text; returns `false` when nothing is selected.
    pub(super) fn copy_selection(&self, cx: &Context<'_, Self>) -> bool {
        let Some(text) = self.selected_text() else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }

    /// Pastes the clipboard text into the active tab's program (bracketed when the program asked
    /// for it); returns `false` when there is no text or the tab takes no input.
    pub(super) fn paste_clipboard(&mut self, cx: &mut Context<'_, Self>) -> bool {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return false;
        };
        let Some(session) = self.writable_session() else {
            return false;
        };
        session.scroll_to_bottom();
        if let Err(err) = session.paste(&text) {
            warn!(?err, "Terminal paste failed");
        }
        if self.selection.is_some() {
            self.clear_selection();
            cx.notify();
        }
        true
    }

    /// Clears the active tab's output and scrollback without writing to its program; returns
    /// `false` when there is no tab.
    pub(super) fn clear_active_tab(&mut self, cx: &mut Context<'_, Self>) -> bool {
        let Some(session) = self.active_session() else {
            return false;
        };
        session.clear();
        self.clear_selection();
        self.restart_find_after_clear(cx);
        cx.notify();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::MenuItems;

    #[test]
    fn copy_needs_a_selection() {
        assert!(MenuItems::new(true, true, true).copy);
        assert!(!MenuItems::new(false, true, true).copy);
        assert!(MenuItems::new(true, false, false).copy);
    }

    #[test]
    fn paste_needs_input_and_clipboard_text() {
        assert!(MenuItems::new(false, true, true).paste);
        // Read-only output or an ended session.
        assert!(!MenuItems::new(false, false, true).paste);
        assert!(!MenuItems::new(false, true, false).paste);
    }
}
