//! Whether anything of a window is on a screen.

use gpui::WindowVisibility;
use objc2_app_kit::NSWindowOcclusionState;

use crate::window::MacWindowState;

pub(crate) fn visibility(state: &MacWindowState) -> WindowVisibility {
    let is_visible = state
        .native_window()
        .occlusionState()
        .contains(NSWindowOcclusionState::Visible);
    if is_visible {
        WindowVisibility::Visible
    } else {
        WindowVisibility::Hidden
    }
}
