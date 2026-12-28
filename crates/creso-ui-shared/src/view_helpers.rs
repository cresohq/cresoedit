//! Common presentation helpers for GitHub, Pilot, and Routines views.

use creso_kit::component::{ActiveTheme, Icon, Sizable};
use creso_kit::{App, Div, FontWeight, Hsla, IntoElement, ParentElement, Styled, div};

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
