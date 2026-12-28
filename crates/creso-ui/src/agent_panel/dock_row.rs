//! What fits into the top row of the agent dock, decided from the dock's width before it is drawn.
//!
//! Every button there has a fixed size, so the widths are sums: rems that grow with the interface
//! zoom, and pixels for what the window has in its corner.

use super::provider_icon::new_chat_button_size_rems;

/// Width of one dock action (Pilot, archive, fullscreen, settings, close).
pub(super) const ACTION_WIDTH_REMS: f32 = 1.25;
/// Space between the buttons and an edge of the dock that has no window corner.
pub(super) const EDGE_REMS: f32 = 0.375;
/// The empty space that always stays in the row to move the window.
pub(super) const GRAB_REMS: f32 = 0.75;

/// Which buttons share the top row; the others go below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DockRow {
    /// New-chat buttons and actions.
    Everything,
    /// Only the actions.
    Actions,
    /// Only what the window has in its corner: a small zoom shrinks the dock and its buttons, but
    /// not the window buttons.
    Corner,
}

/// What wants to be in the top row.
#[derive(Clone, Copy, Debug)]
pub(super) struct DockRowContent {
    /// Width inside the dock's border, in pixels.
    pub(super) width: f32,
    /// Size of one rem in pixels.
    pub(super) rem: f32,
    /// Width of the window corner in pixels, zero without one.
    pub(super) corner: f32,
    pub(super) new_chats: usize,
    pub(super) actions: usize,
}

impl DockRow {
    pub(super) fn fitting(content: DockRowContent) -> Self {
        let edges = if content.corner > 0.0 { 1.0 } else { 2.0 };
        let actions = buttons_rems(content.actions, ACTION_WIDTH_REMS);
        let new_chats = buttons_rems(content.new_chats, new_chat_button_size_rems().0);
        let fits = |rems: f32| rems.mul_add(content.rem, content.corner) <= content.width;

        let without_new_chats = EDGE_REMS.mul_add(edges, GRAB_REMS) + actions;
        if fits(without_new_chats + new_chats) {
            Self::Everything
        } else if fits(without_new_chats) {
            Self::Actions
        } else {
            Self::Corner
        }
    }
}

/// Width of `count` buttons next to each other. The dock leaves no gaps between them, only the
/// padding inside each button, so that four providers fit at the default width.
fn buttons_rems(count: usize, width: f32) -> f32 {
    f32::from(u16::try_from(count).unwrap_or(u16::MAX)) * width
}

#[cfg(test)]
mod tests {
    use super::{DockRow, DockRowContent};

    /// The app menu button at 100 % zoom.
    const MENU: f32 = 30.0;
    const TRAFFIC_LIGHTS: f32 = 76.0;
    /// Three window buttons with the space before them.
    const BUTTONS: f32 = 126.0;

    /// The row of a dock `width` wide at `zoom`, with Pilot on. Its border takes one pixel.
    fn row(width: f32, zoom: f32, corner: f32, new_chats: usize) -> DockRow {
        DockRow::fitting(DockRowContent {
            width: width.mul_add(zoom, -1.0),
            rem: 16.0 * zoom,
            corner,
            new_chats,
            actions: 5,
        })
    }

    #[test]
    fn the_new_chat_buttons_go_below_first_and_the_actions_last() {
        use DockRow::{Actions, Corner, Everything};
        let cases = [
            ("default width, menu", row(320.0, 1.0, MENU, 4), Everything),
            ("five providers", row(320.0, 1.0, MENU, 5), Actions),
            ("five, wider", row(360.0, 1.0, MENU, 5), Everything),
            ("no corner", row(320.0, 1.0, 0.0, 4), Everything),
            ("narrowest, menu", row(260.0, 1.0, MENU, 4), Actions),
            ("narrowest, one agent", row(260.0, 1.0, MENU, 1), Everything),
            (
                "traffic lights",
                row(320.0, 1.0, TRAFFIC_LIGHTS, 4),
                Actions,
            ),
            ("window buttons", row(320.0, 1.0, BUTTONS, 4), Actions),
            ("wide, buttons", row(420.0, 1.0, BUTTONS, 4), Everything),
            ("narrowest, buttons", row(260.0, 1.0, BUTTONS, 4), Actions),
            ("small zoom, buttons", row(260.0, 0.7, BUTTONS, 4), Corner),
            (
                "small zoom, menu",
                row(320.0, 0.7, 0.7 * MENU, 4),
                Everything,
            ),
            (
                "large zoom, menu",
                row(320.0, 2.0, 2.0 * MENU, 4),
                Everything,
            ),
            ("no agents", row(260.0, 1.0, MENU, 0), Everything),
        ];
        for (name, actual, expected) in cases {
            assert_eq!(actual, expected, "{name}");
        }
    }
}
