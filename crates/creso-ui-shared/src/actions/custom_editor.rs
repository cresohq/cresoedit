/// Key context of the grid.
pub const CUSTOM_EDITOR_CONTEXT: &str = "CustomEditor";

creso_kit::actions!(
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
