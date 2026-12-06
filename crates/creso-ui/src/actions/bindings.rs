//! Fixed, non-customizable bindings: the ones every style shares and the ones that depend on the
//! [`KeyStyle`] (anything on the main modifier, plus each platform's own extras).

use gpui_kit::base::input::{
    Copy, Cut, DeleteToBeginningOfLine, DeleteToEndOfLine, DeleteToNextWordEnd,
    DeleteToPreviousWordStart, Indent, MoveEnd, MoveHome, MoveToEnd, MoveToNextWord,
    MoveToPreviousWord, MoveToStart, Outdent, SelectAll, SelectToEnd, SelectToStart,
    ToggleCodeActions,
};
use gpui_kit::component::input::{
    Paste, Redo, SelectToEndOfLine, SelectToNextWordEnd, SelectToPreviousWordStart,
    SelectToStartOfLine, Undo,
};
use gpui_kit::{Action, KeyBinding, NoAction};

use super::style::KeyStyle;
use super::{
    CloseFileFind, CycleFindField, DismissModal, EDITOR_CONTEXT, MODAL_LIST_CONTEXT,
    MinimizeWindow, ModalSelectNext, ModalSelectPrev, NextTab, PrevTab, Quit, SIDEBAR_TREE_CONTEXT,
    SidebarDeleteSelected, SidebarExtendNext, SidebarExtendPrev, SidebarSelectNext,
    SidebarSelectPrev, TERMINAL_CONTEXT, TerminalSendBackTab, TerminalSendTab, ToggleFullscreen,
    ToggleLineComment, ZoomIn,
};
use crate::workspace::pdf_view::{
    PDF_CONTEXT, PdfCopy, PdfDelete, PdfEscape, PdfFind, PdfFirstPage, PdfHighlight, PdfLastPage,
    PdfPageDown, PdfPageUp, PdfRedo, PdfSelectAll, PdfUndo,
};

/// Code editors only, not single-line inputs that share the `Input` context.
const EDITOR_MODE_CONTEXT: &str = "Input && mode == editor";
/// Selectable text outside inputs (Markdown, chat messages).
const TEXT_VIEW_CONTEXT: &str = "TextView";

/// A fixed binding whose keystroke is written with `secondary-` and resolved for a style when it
/// is registered (see [`super::style::resolve_binding`]).
pub(super) struct StyledBinding {
    pub(super) key: &'static str,
    pub(super) context: Option<&'static str>,
    pub(super) action: Box<dyn Action>,
}

fn styled(key: &'static str, action: impl Action, context: Option<&'static str>) -> StyledBinding {
    StyledBinding {
        key,
        context,
        action: Box::new(action),
    }
}

/// Bindings without the main modifier: the same keystrokes in every style, registered once.
pub(super) fn plain_key_bindings() -> Vec<KeyBinding> {
    let pdf = Some(PDF_CONTEXT);
    vec![
        // Modal & Find navigation
        KeyBinding::new("escape", DismissModal, None),
        KeyBinding::new("escape", CloseFileFind, Some("FileFind")),
        KeyBinding::new("escape", CloseFileFind, Some("FileFind && Input")),
        KeyBinding::new("tab", CycleFindField, Some("FileFind && Input")),
        KeyBinding::new("shift-tab", CycleFindField, Some("FileFind && Input")),
        // Reinforced word selection (Option on macOS, Alt on Linux)
        KeyBinding::new(
            "shift-alt-left",
            SelectToPreviousWordStart,
            Some(EDITOR_CONTEXT),
        ),
        KeyBinding::new("shift-alt-right", SelectToNextWordEnd, Some(EDITOR_CONTEXT)),
        // Sidebar navigation
        KeyBinding::new("delete", SidebarDeleteSelected, Some(SIDEBAR_TREE_CONTEXT)),
        KeyBinding::new("up", SidebarSelectPrev, Some(SIDEBAR_TREE_CONTEXT)),
        KeyBinding::new("down", SidebarSelectNext, Some(SIDEBAR_TREE_CONTEXT)),
        KeyBinding::new("shift-up", SidebarExtendPrev, Some(SIDEBAR_TREE_CONTEXT)),
        KeyBinding::new("shift-down", SidebarExtendNext, Some(SIDEBAR_TREE_CONTEXT)),
        // Terminal Tab completion (overrides Root's global focus-next Tab binding)
        KeyBinding::new("tab", TerminalSendTab, Some(TERMINAL_CONTEXT)),
        KeyBinding::new("shift-tab", TerminalSendBackTab, Some(TERMINAL_CONTEXT)),
        // Modal list navigation (Spotlight Quick Open, Branch Switcher)
        KeyBinding::new("up", ModalSelectPrev, Some(MODAL_LIST_CONTEXT)),
        KeyBinding::new("down", ModalSelectNext, Some(MODAL_LIST_CONTEXT)),
        KeyBinding::new("up", ModalSelectPrev, Some("ModalList && Input")),
        KeyBinding::new("down", ModalSelectNext, Some("ModalList && Input")),
        // Focused PDF tab
        KeyBinding::new("delete", PdfDelete, pdf),
        KeyBinding::new("backspace", PdfDelete, pdf),
        KeyBinding::new("escape", PdfEscape, pdf),
        KeyBinding::new("pageup", PdfPageUp, pdf),
        KeyBinding::new("pagedown", PdfPageDown, pdf),
        KeyBinding::new("home", PdfFirstPage, pdf),
        KeyBinding::new("end", PdfLastPage, pdf),
    ]
}

/// Bindings that depend on the style: everything on the main modifier, then the extras of the
/// style's platform conventions.
pub(super) fn styled_key_bindings(style: KeyStyle) -> Vec<StyledBinding> {
    let editor = Some(EDITOR_CONTEXT);
    let editor_mode = Some(EDITOR_MODE_CONTEXT);
    let sidebar = Some(SIDEBAR_TREE_CONTEXT);
    let pdf = Some(PDF_CONTEXT);
    let mut bindings = vec![
        // Zoom keyboard layout aliases (US & German QWERTZ)
        styled("secondary-=", ZoomIn, None),
        styled("secondary-shift-=", ZoomIn, None),
        // Toggle Line Comment keyboard layout aliases (German QWERTZ Shift+7 = `/`)
        styled("secondary-shift-/", ToggleLineComment, editor_mode),
        styled("secondary-shift-7", ToggleLineComment, editor_mode),
        // Reinforced editor history bindings
        styled("secondary-z", Undo, editor),
        styled("secondary-shift-z", Redo, editor),
        // Plain-text paste (agent composer skips attachments when Shift is held)
        styled("secondary-shift-v", Paste, editor),
        styled("ctrl-shift-v", Paste, editor),
        // Sidebar history bindings
        styled("secondary-z", Undo, sidebar),
        styled("secondary-shift-z", Redo, sidebar),
        // Focused PDF tab (find, copy, page tools, navigation)
        styled("secondary-c", PdfCopy, pdf),
        styled("secondary-a", PdfSelectAll, pdf),
        styled("secondary-f", PdfFind, pdf),
        styled("secondary-z", PdfUndo, pdf),
        styled("secondary-shift-z", PdfRedo, pdf),
        styled("secondary-shift-h", PdfHighlight, pdf),
        styled("secondary-up", PdfFirstPage, pdf),
        styled("secondary-down", PdfLastPage, pdf),
    ];
    match style {
        KeyStyle::Mac => bindings.extend(mac_layout_bindings()),
        KeyStyle::LinuxSuper => {
            bindings.extend(mac_layout_bindings());
            bindings.extend(mac_editing_bindings());
            bindings.push(styled("f11", ToggleFullscreen, None));
        }
        KeyStyle::LinuxCtrl => bindings.extend([
            styled("ctrl-q", Quit, None),
            styled("f11", ToggleFullscreen, None),
            // Browser-style tab cycling alongside Ctrl+Tab
            styled("ctrl-pagedown", NextTab, None),
            styled("ctrl-pageup", PrevTab, None),
            // The terminal's own copy and paste keys: no shortcut may take them there.
            styled("ctrl-shift-c", NoAction, Some(TERMINAL_CONTEXT)),
            styled("ctrl-shift-v", NoAction, Some(TERMINAL_CONTEXT)),
        ]),
    }
    // Emacs-style paste that macOS text fields offer everywhere.
    if cfg!(target_os = "macos") {
        bindings.push(styled("ctrl-v", Paste, Some("AgentComposer > Input")));
    }
    bindings
}

/// Application and window shortcuts of the macOS layout (Cmd on a Mac, Super on Linux).
fn mac_layout_bindings() -> Vec<StyledBinding> {
    let editor = Some(EDITOR_CONTEXT);
    vec![
        // Application & Window controls
        styled("secondary-q", Quit, None),
        styled("secondary-m", MinimizeWindow, None),
        styled("ctrl-secondary-f", ToggleFullscreen, None),
        // Standard macOS Option+Cmd+Left/Right tab cycling aliases alongside Ctrl+Tab
        styled("secondary-alt-right", NextTab, None),
        styled("secondary-alt-left", PrevTab, None),
        // Reinforced macOS editor selection bindings
        styled("shift-secondary-left", SelectToStartOfLine, editor),
        styled("shift-secondary-right", SelectToEndOfLine, editor),
    ]
}

/// The macOS text-editing keys of the editor component. The component registers them only on
/// macOS, so the macOS layout on Linux adds them here with Super in the role of Cmd. The
/// component's own Ctrl bindings stay active next to them.
fn mac_editing_bindings() -> Vec<StyledBinding> {
    let editor = Some(EDITOR_CONTEXT);
    let text = Some(TEXT_VIEW_CONTEXT);
    vec![
        styled("secondary-a", SelectAll, editor),
        styled("secondary-c", Copy, editor),
        styled("secondary-x", Cut, editor),
        styled("secondary-v", Paste, editor),
        styled("secondary-left", MoveHome, editor),
        styled("secondary-right", MoveEnd, editor),
        styled("secondary-up", MoveToStart, editor),
        styled("secondary-down", MoveToEnd, editor),
        styled("secondary-shift-up", SelectToStart, editor),
        styled("secondary-shift-down", SelectToEnd, editor),
        styled("alt-left", MoveToPreviousWord, editor),
        styled("alt-right", MoveToNextWord, editor),
        styled("secondary-backspace", DeleteToBeginningOfLine, editor),
        styled("secondary-delete", DeleteToEndOfLine, editor),
        styled("alt-backspace", DeleteToPreviousWordStart, editor),
        styled("alt-delete", DeleteToNextWordEnd, editor),
        styled("secondary-]", Indent, editor),
        styled("secondary-[", Outdent, editor),
        styled("secondary-.", ToggleCodeActions, editor),
        styled("secondary-c", Copy, text),
        styled("secondary-a", SelectAll, text),
    ]
}

#[cfg(test)]
mod tests;
