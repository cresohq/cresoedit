//! Shortcuts of a focused custom editor grid. They are actions bound in the grid's key context
//! because workspace bindings (Escape, ⌘F, …) would take the keys before a key-down handler.

use creso_extensions::editors::{Input, Shortcut};
use gpui_kit::{Context, Div, InteractiveElement as _, Stateful, Window};

use super::view::CustomEditorView;

/// Key context of the grid.
pub(crate) const CUSTOM_EDITOR_CONTEXT: &str = "CustomEditor";

gpui_kit::actions!(
    custom_editor,
    [
        #[derive(Eq)]
        GridCopy,
        #[derive(Eq)]
        GridCut,
        #[derive(Eq)]
        GridPaste,
        #[derive(Eq)]
        GridUndo,
        #[derive(Eq)]
        GridRedo,
        #[derive(Eq)]
        GridSelectAll,
        #[derive(Eq)]
        GridGoTo,
        #[derive(Eq)]
        GridEscape,
        #[derive(Eq)]
        GridTab,
        #[derive(Eq)]
        GridShiftTab,
    ]
);

impl CustomEditorView {
    /// Whether edit input may go to the extension.
    const fn editable(&self) -> bool {
        !self.layout.read_only
    }

    fn on_paste(&mut self, cx: &mut Context<'_, Self>) {
        if !self.editable() {
            return;
        }
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.send(Input::Paste { text }, cx);
        }
    }

    fn on_select_all(&mut self, cx: &mut Context<'_, Self>) {
        if self.layout.own_navigation {
            self.send(Input::SelectAll, cx);
            return;
        }
        let last = creso_extensions::editors::Cell {
            row: self.layout.rows.saturating_sub(1),
            column: u16::try_from(self.layout.columns.len().saturating_sub(1)).unwrap_or(0),
        };
        self.selection = creso_extensions::editors::Selection {
            cursor: last,
            anchor: Some(creso_extensions::editors::Cell::default()),
        };
        self.reveal_cursor();
        self.selection_moved(cx);
    }

    fn on_escape(&mut self, cx: &mut Context<'_, Self>) {
        if self.layout.own_navigation {
            self.send(key("escape", false), cx);
        } else if self.selection.anchor.take().is_some() {
            self.selection_moved(cx);
        } else {
            // Nothing to do here: the workspace may use Escape.
            cx.propagate();
        }
    }

    fn on_go_to(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.open_prompt_for(Shortcut::GoTo, window, cx) {
            cx.propagate();
        }
    }

    /// ⌘F on the tab's root: also covers the prompt field, and wins over Find in File.
    pub(super) fn on_find(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.open_prompt_for(Shortcut::Find, window, cx) {
            cx.propagate();
        }
    }
}

fn key(name: &str, shift: bool) -> Input {
    Input::Key {
        key: name.to_owned(),
        modifiers: creso_extensions::editors::Modifiers {
            shift,
            ..Default::default()
        },
    }
}

/// Adds the grid's shortcut handlers to `base`.
pub(super) fn with_actions(
    base: Stateful<Div>,
    cx: &Context<'_, CustomEditorView>,
) -> Stateful<Div> {
    base.on_action(cx.listener(|this, _: &GridCopy, _, cx| this.send(Input::Copy, cx)))
        .on_action(cx.listener(|this, _: &GridCut, _, cx| {
            if this.editable() {
                this.send(Input::Cut, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &GridPaste, _, cx| this.on_paste(cx)))
        .on_action(cx.listener(|this, _: &GridUndo, _, cx| {
            if this.editable() {
                this.send(Input::Undo, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &GridRedo, _, cx| {
            if this.editable() {
                this.send(Input::Redo, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &GridSelectAll, _, cx| this.on_select_all(cx)))
        .on_action(cx.listener(|this, _: &GridGoTo, window, cx| this.on_go_to(window, cx)))
        .on_action(cx.listener(|this, _: &GridEscape, _, cx| this.on_escape(cx)))
        .on_action(cx.listener(|this, _: &GridTab, _, cx| this.send(key("tab", false), cx)))
        .on_action(cx.listener(|this, _: &GridShiftTab, _, cx| this.send(key("tab", true), cx)))
}
