//! Provider icons and the agent dock's new-chat buttons.
//!
//! Every provider gets the same box: the icon is drawn at one fixed size, and each new-chat
//! button has a fixed outer size, so the row stays even no matter how heavy a provider's mark is.

use creso_agents::ProviderId;
use creso_kit::{Div, ParentElement, Styled, div, img, rems};

/// Side length of a provider icon, in rems (chat tabs, settings cards, dock buttons).
pub(crate) const PROVIDER_ICON_REMS: f32 = 1.5;
/// Width of the box that holds the "+" glyph, so its font metrics do not change the width.
const NEW_CHAT_PLUS_REMS: f32 = 0.5;
/// Space between the "+" box and the icon.
const NEW_CHAT_GAP_REMS: f32 = 0.125;
/// Padding inside a new-chat button on each side.
const NEW_CHAT_PADDING_REMS: f32 = 0.25;

/// Outer `(width, height)` of a new-chat button in rems, identical for every provider.
pub(crate) const fn new_chat_button_size_rems() -> (f32, f32) {
    let width = (NEW_CHAT_PADDING_REMS + NEW_CHAT_PADDING_REMS)
        + NEW_CHAT_PLUS_REMS
        + NEW_CHAT_GAP_REMS
        + PROVIDER_ICON_REMS;
    let height = (NEW_CHAT_PADDING_REMS + NEW_CHAT_PADDING_REMS) + PROVIDER_ICON_REMS;
    (width, height)
}

/// A provider's icon in its fixed square box.
pub(crate) fn provider_icon(provider: ProviderId) -> Div {
    let path = format!("agents/{}.png", provider.as_str());
    div()
        .size(rems(PROVIDER_ICON_REMS))
        .flex_shrink_0()
        .child(img(path).size_full())
}

/// The "+" and provider icon inside a new-chat button, laid out in fixed boxes.
pub(crate) fn new_chat_button_content(provider: ProviderId) -> Div {
    div()
        .flex()
        .items_center()
        .gap(rems(NEW_CHAT_GAP_REMS))
        .child(
            div()
                .w(rems(NEW_CHAT_PLUS_REMS))
                .flex_shrink_0()
                .flex()
                .justify_center()
                .child("+"),
        )
        .child(provider_icon(provider))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_chat_button_fits_plus_and_icon() {
        let (width, height) = new_chat_button_size_rems();
        let content = NEW_CHAT_PLUS_REMS + NEW_CHAT_GAP_REMS + PROVIDER_ICON_REMS;
        assert!(width >= content + (NEW_CHAT_PADDING_REMS + NEW_CHAT_PADDING_REMS));
        // The icon must not be clipped by the button's height (xsmall buttons are 1.25rem).
        assert!(height >= PROVIDER_ICON_REMS);
        assert!(height > 1.25);
    }
}
