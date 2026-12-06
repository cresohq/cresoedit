//! Where the keyboard focus goes when the element holding it is hidden or removed.
//!
//! GPUI sends keys along the dispatch path of the focused element. When that element is no
//! longer drawn, the path shrinks to the window root and the workspace's action listeners stop
//! receiving shortcuts. These decisions keep a drawn element focused, so the next shortcut works
//! without a click. They only run at the moment a panel is hidden or the focus is lost, never per
//! frame or keystroke.

/// Key context on the sidebar's root element, used to tell whether the focus is inside it.
pub(crate) const SIDEBAR_CONTEXT: &str = "Sidebar";

/// Where to move the keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FocusTarget {
    /// Leave the focus where it is.
    Keep,
    /// The active editor tab, or the workspace when no tab is open.
    ActiveEditor,
    /// The closest element around the removed one that is still drawn and can take the focus.
    Ancestor,
    /// The workspace root, which handles every workspace shortcut.
    Workspace,
}

/// Where the focus goes after a panel is hidden.
///
/// Only a panel that held the focus hands it to the editor; hiding a panel never takes the
/// focus away from the editor, the terminal, or the agent chat.
pub(crate) const fn after_hiding_panel(panel_had_focus: bool) -> FocusTarget {
    if panel_had_focus {
        FocusTarget::ActiveEditor
    } else {
        FocusTarget::Keep
    }
}

/// Where the focus goes after the focused element disappeared for any other reason.
///
/// The closest drawn ancestor keeps the user in the same area (for example the Explorer after an
/// inline field closes); without one, the workspace root still handles every shortcut.
pub(crate) const fn after_focus_lost(has_drawn_ancestor: bool) -> FocusTarget {
    if has_drawn_ancestor {
        FocusTarget::Ancestor
    } else {
        FocusTarget::Workspace
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hiding_a_panel_with_the_focus_moves_it_to_the_editor() {
        assert_eq!(after_hiding_panel(true), FocusTarget::ActiveEditor);
    }

    #[test]
    fn hiding_a_panel_without_the_focus_leaves_it_alone() {
        assert_eq!(after_hiding_panel(false), FocusTarget::Keep);
    }

    #[test]
    fn lost_focus_prefers_the_closest_drawn_ancestor() {
        assert_eq!(after_focus_lost(true), FocusTarget::Ancestor);
    }

    #[test]
    fn lost_focus_without_an_ancestor_goes_to_the_workspace() {
        assert_eq!(after_focus_lost(false), FocusTarget::Workspace);
    }
}
