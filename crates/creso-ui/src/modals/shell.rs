//! Shared modal shell and focus-safe presentation helpers for every CresoEdit overlay.
//!
//! All new modals should use [`modal_card`] + [`CresoWorkspace::present_modal`] +
//! `wrap_modal_backdrop(...)` so positioning (always centered), styling, click-blocking, and focus
//! handoff stay consistent and never leak keystrokes back to the background editor.

use creso_kit::component::ActiveTheme;
use creso_kit::{
    App, Context, ElementId, FocusHandle, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Stateful, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

/// Builds a standardized, centered CresoEdit modal card with header, theme border, and shadow.
pub(crate) fn modal_card(
    id: impl Into<ElementId>,
    width_px: f32,
    title: impl IntoElement,
    subtitle: Option<String>,
    focus_handle: Option<&FocusHandle>,
    cx: &App,
) -> Stateful<creso_kit::Div> {
    let theme = cx.theme();
    let fg = theme.popover_foreground;
    let muted = theme.muted_foreground;

    let mut header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .px_4()
        .py_2p5()
        .border_b_1()
        .border_color(theme.border)
        .child(div().text_sm().text_color(fg).child(title));

    if let Some(sub) = subtitle {
        header = header.child(div().text_xs().text_color(muted).child(sub));
    }

    let mut card = div()
        .id(id)
        .flex()
        .flex_col()
        .w(px(width_px))
        .max_w(px(width_px))
        .bg(theme.popover)
        .text_color(fg)
        .border_1()
        .border_color(theme.border)
        .rounded_xl()
        .shadow_xl()
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation());

    if let Some(handle) = focus_handle {
        card = card.track_focus(handle);
    }

    card.child(header)
}

/// Builds the small card that asks for a new name: a title, a note, then what the caller adds.
pub(crate) fn name_prompt_card(
    id: &'static str,
    title: &'static str,
    note: impl IntoElement,
    cx: &App,
) -> Stateful<creso_kit::Div> {
    let theme = cx.theme();
    div()
        .id(id)
        .flex()
        .flex_col()
        .w(px(420.0))
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
        .border_1()
        .border_color(theme.border)
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .text_sm()
                .font_weight(creso_kit::FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(note),
        )
}

impl CresoWorkspace {
    /// Presents `modal` and transfers focus cleanly both immediately and after the current
    /// input event finishes, so background editors cannot steal focus back on mouse clicks.
    pub(crate) fn present_modal(
        &mut self,
        modal: ActiveModal,
        focus_handle: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.cancel_theme_preview(window, cx);
        crate::workspace::formatting::remember_formatter_install_choice(self, cx);
        self.modal.active = Some(modal);
        if let Some(handle) = focus_handle {
            handle.focus(window, cx);
            window.defer(cx, move |window, cx| {
                handle.focus(window, cx);
            });
        }
        cx.notify();
    }
}
