//! The centered column chats get in the fullscreen AI workspace, so their lines stay readable on a
//! wide window (the Chat width setting). The dock always uses its whole width.
//!
//! The message list itself keeps the whole width and centers its rows, so the wheel scrolls the
//! chat beside the column too.

use creso_kit::{AnyElement, Div, IntoElement, ParentElement, Rems, Styled, div, rems};

use super::AgentPanelView;

impl AgentPanelView {
    /// The widest a chat gets here; `None` when it uses the whole width.
    pub(super) fn chat_column(&self) -> Option<Rems> {
        if !self.is_fullscreen() {
            return None;
        }
        self.state.config.areas.chat_width.max_rems().map(rems)
    }
}

/// Centers `child` in a column of at most `column`, or leaves it as it is.
pub(super) fn in_column(column: Option<Rems>, child: impl IntoElement) -> AnyElement {
    match column {
        Some(width) => column_box(width).child(child).into_any_element(),
        None => child.into_any_element(),
    }
}

fn column_box(width: Rems) -> Div {
    div().flex().flex_col().w_full().max_w(width).mx_auto()
}
