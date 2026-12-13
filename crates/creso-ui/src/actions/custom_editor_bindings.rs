//! Fixed keys of a focused custom editor grid (extension editors through `ui.editors`). Arrows,
//! typing and the other keys reach the grid as key events; these are the keys that global
//! bindings would otherwise take first.

use gpui_kit::KeyBinding;

use super::bindings::{StyledBinding, styled};
use super::style::KeyStyle;
use crate::workspace::custom_editor::{
    CUSTOM_EDITOR_CONTEXT, GridCopy, GridCut, GridEscape, GridGoTo, GridPaste, GridRedo,
    GridSelectAll, GridShiftTab, GridTab, GridUndo,
};
use creso_core::KeymapPreset;

/// Keys of a focused grid without the main modifier.
pub(super) fn plain_bindings() -> [KeyBinding; 3] {
    let grid = Some(CUSTOM_EDITOR_CONTEXT);
    [
        KeyBinding::new("escape", GridEscape, grid),
        KeyBinding::new("tab", GridTab, grid),
        KeyBinding::new("shift-tab", GridShiftTab, grid),
    ]
}

/// Keys of a focused grid on the main modifier, with the Emacs preset's clipboard keys as in
/// the table grid.
pub(super) fn styled_bindings(style: KeyStyle, preset: KeymapPreset) -> Vec<StyledBinding> {
    let grid = Some(CUSTOM_EDITOR_CONTEXT);
    let mut bindings = vec![
        styled("secondary-z", GridUndo, grid),
        styled("secondary-shift-z", GridRedo, grid),
        styled("secondary-g", GridGoTo, grid),
    ];
    if preset == KeymapPreset::Emacs && style == KeyStyle::LinuxCtrl {
        bindings.extend([
            styled("ctrl-w", GridCut, grid),
            styled("alt-w", GridCopy, grid),
            styled("ctrl-y", GridPaste, grid),
            styled("ctrl-x h", GridSelectAll, grid),
        ]);
    } else {
        bindings.extend([
            styled("secondary-a", GridSelectAll, grid),
            styled("secondary-c", GridCopy, grid),
            styled("secondary-x", GridCut, grid),
            styled("secondary-v", GridPaste, grid),
        ]);
    }
    bindings
}
