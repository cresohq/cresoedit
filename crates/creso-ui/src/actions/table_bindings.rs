//! Fixed keys of a focused table grid (Creso Tables).

use gpui_kit::KeyBinding;

use super::bindings::{StyledBinding, styled};
use super::style::KeyStyle;
use crate::workspace::table_view::{
    TABLE_CONTEXT, TableClearCells, TableCopy, TableCut, TableDown, TableEditCell, TableEnd,
    TableEscape, TableFind, TableLeft, TableNextCell, TablePageDown, TablePageUp, TablePaste,
    TablePreviousCell, TableRedo, TableRight, TableRowEnd, TableRowStart, TableSelectAll,
    TableSelectDown, TableSelectEnd, TableSelectLeft, TableSelectPageDown, TableSelectPageUp,
    TableSelectRight, TableSelectRowEnd, TableSelectRowStart, TableSelectStart, TableSelectUp,
    TableStart, TableUndo, TableUp,
};
use creso_core::KeymapPreset;

/// Keys of a focused grid without the main modifier.
pub(super) fn plain_bindings() -> [KeyBinding; 23] {
    let table = Some(TABLE_CONTEXT);
    [
        KeyBinding::new("left", TableLeft, table),
        KeyBinding::new("right", TableRight, table),
        KeyBinding::new("up", TableUp, table),
        KeyBinding::new("down", TableDown, table),
        KeyBinding::new("shift-left", TableSelectLeft, table),
        KeyBinding::new("shift-right", TableSelectRight, table),
        KeyBinding::new("shift-up", TableSelectUp, table),
        KeyBinding::new("shift-down", TableSelectDown, table),
        KeyBinding::new("pageup", TablePageUp, table),
        KeyBinding::new("pagedown", TablePageDown, table),
        KeyBinding::new("shift-pageup", TableSelectPageUp, table),
        KeyBinding::new("shift-pagedown", TableSelectPageDown, table),
        KeyBinding::new("home", TableRowStart, table),
        KeyBinding::new("end", TableRowEnd, table),
        KeyBinding::new("shift-home", TableSelectRowStart, table),
        KeyBinding::new("shift-end", TableSelectRowEnd, table),
        KeyBinding::new("enter", TableEditCell, table),
        KeyBinding::new("f2", TableEditCell, table),
        KeyBinding::new("tab", TableNextCell, table),
        KeyBinding::new("shift-tab", TablePreviousCell, table),
        KeyBinding::new("backspace", TableClearCells, table),
        KeyBinding::new("delete", TableClearCells, table),
        KeyBinding::new("escape", TableEscape, table),
    ]
}

/// Keys of a focused grid on the main modifier. The Emacs preset with the Linux Ctrl
/// shortcuts needs `Ctrl+X` for its `C-x` chords, so cut, copy, paste, and select all move to
/// Emacs's keys there, as in the text editor.
pub(super) fn styled_bindings(style: KeyStyle, preset: KeymapPreset) -> Vec<StyledBinding> {
    let table = Some(TABLE_CONTEXT);
    let mut bindings = vec![
        styled("secondary-up", TableStart, table),
        styled("secondary-down", TableEnd, table),
        styled("secondary-left", TableRowStart, table),
        styled("secondary-right", TableRowEnd, table),
        styled("secondary-shift-up", TableSelectStart, table),
        styled("secondary-shift-down", TableSelectEnd, table),
        styled("secondary-z", TableUndo, table),
        styled("secondary-shift-z", TableRedo, table),
        styled("secondary-f", TableFind, table),
    ];
    if preset == KeymapPreset::Emacs && style == KeyStyle::LinuxCtrl {
        bindings.extend([
            styled("ctrl-w", TableCut, table),
            styled("alt-w", TableCopy, table),
            styled("ctrl-y", TablePaste, table),
            styled("ctrl-x h", TableSelectAll, table),
        ]);
    } else {
        bindings.extend([
            styled("secondary-a", TableSelectAll, table),
            styled("secondary-c", TableCopy, table),
            styled("secondary-x", TableCut, table),
            styled("secondary-v", TablePaste, table),
        ]);
    }
    bindings
}
