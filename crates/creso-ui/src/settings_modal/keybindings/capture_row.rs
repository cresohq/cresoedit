//! The Mac keyboard hint and the "Capture desktop shortcuts" row under the Shortcut style row
//! (Linux, macOS style). Decisions and strings live in [`crate::desktop_shortcuts`].

use gpui_kit::component::{ActiveTheme, Disableable as _, Sizable as _, switch::Switch};
use gpui_kit::{Context, Div, ParentElement, Styled, div};

use crate::desktop_shortcuts::{CAPTURE_TITLE, SETTINGS_HINT, capture_row, current_support};
use crate::workspace::CresoWorkspace;

/// The hint and the capture row. The support is a cheap read of the display connection.
pub(super) fn render_mac_keyboard_help(
    workspace: &CresoWorkspace,
    cx: &Context<'_, CresoWorkspace>,
) -> [Div; 2] {
    let row = capture_row(current_support());
    let switch = Switch::new("settings-capture-desktop-shortcuts")
        .small()
        // A switch that cannot do anything here reads as off, whatever the config says.
        .checked(row.enabled && workspace.config.capture_desktop_shortcuts)
        .disabled(!row.enabled)
        .accessibility_label(String::from(CAPTURE_TITLE.text()))
        .on_change(cx.listener(|this, enabled, _, cx| {
            this.set_capture_desktop_shortcuts(*enabled, cx);
        }));
    [
        div()
            .px_2p5()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(SETTINGS_HINT.text()),
        workspace.render_setting_row(CAPTURE_TITLE.text(), row.description, switch, cx),
    ]
}
