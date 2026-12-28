//! Common presentation helpers for GitHub, Pilot, and Routines views.

use creso_kit::component::{ActiveTheme, Icon, Sizable};
use creso_kit::{
    App, ClickEvent, Div, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Stateful, StatefulInteractiveElement, Styled, Window, div, rgba,
};

/// Colors a badge uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Success,
    Warning,
    Danger,
}

/// Color of a tone in the current theme.
pub fn tone_color(tone: Tone, cx: &App) -> Hsla {
    let theme = cx.theme();
    match tone {
        Tone::Neutral => theme.muted_foreground,
        Tone::Success => theme.success,
        Tone::Warning => theme.warning,
        Tone::Danger => theme.danger,
    }
}

/// Rounded outline badge.
pub fn badge(label: impl Into<creso_kit::SharedString>, tone: Tone, cx: &App) -> Div {
    let color = tone_color(tone, cx);
    div()
        .px_1p5()
        .rounded_md()
        .border_1()
        .border_color(color)
        .text_xs()
        .text_color(color)
        .child(label.into())
}

/// Section heading in caps.
pub fn section_title(text: impl Into<creso_kit::SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// Muted explanatory line with an icon.
pub fn hint_row(
    icon: creso_kit::assets::IconName,
    text: impl Into<creso_kit::SharedString>,
    cx: &App,
) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1p5()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(icon).small())
        .child(text.into())
}

/// Card with a border used for list rows and sections.
pub fn card(cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
}

/// Placeholder text, e.g. while loading.
pub fn muted(text: impl Into<creso_kit::SharedString>, cx: &App) -> impl IntoElement {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// Builds the canonical full-window modal backdrop shared by every floating overlay in CresoEdit.
///
/// Guarantees `.occlude()`, vertical/horizontal centering, plus scroll-wheel and mouse-down
/// propagation blocking so hovering or scrolling anywhere inside an overlay can never bleed
/// through to background editors or sidebars. Window buttons the app draws itself stay above it
/// ([`crate::window_chrome::buttons_above_modal`]).
pub fn modal_backdrop(
    id: impl Into<ElementId>,
    on_dismiss: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x0000_0088))
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_click(on_dismiss)
}
