//! The header of Settings: title, search field, **Modified**, and close.
use creso_kit::component::{ActiveTheme, input::Input};
use creso_kit::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px, relative, rems,
};

use super::{SettingsCategory, SettingsModalState, keybindings, modified, navigation};
use crate::workspace::CresoWorkspace;

/// Narrowest card with everything in one row: the title above the sidebar, a search field of
/// about 10 rem, **Modified**, close, and the space around them.
const ONE_ROW_MIN_REMS: f32 = 33.0;
/// What the shortcut lookup next to the search field takes in addition.
const LOOKUP_REMS: f32 = 7.5;
/// Width below which the shortcut lookup moves below a search field that has its own row.
const SEARCH_MIN_REMS: f32 = 8.0;

/// Whether the shortcut lookup is part of the header.
pub(super) fn shows_lookup(settings: &SettingsModalState) -> bool {
    settings.category == SettingsCategory::Shortcuts && !settings.show_modified
}

/// Whether the search field needs a row of its own in a card of `card_rems`.
pub(super) fn is_compact(card_rems: f32, lookup: bool) -> bool {
    card_rems < ONE_ROW_MIN_REMS + if lookup { LOOKUP_REMS } else { 0.0 }
}

pub(super) fn render(
    settings: &SettingsModalState,
    compact: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let body_text = theme.popover_foreground;
    let hover_surface = theme.secondary_hover;
    // The shortcut lookup takes the place of the search while it is in use.
    let searchable = !settings.shortcut_lookup.active();

    let close = div()
        .id("settings-close-x")
        .flex_shrink_0()
        .px_2()
        .py_0p5()
        .rounded_sm()
        .cursor_pointer()
        .text_sm()
        .text_color(theme.muted_foreground)
        .hover(move |s| s.bg(hover_surface).text_color(body_text))
        .on_click(cx.listener(|this, _, window, cx| {
            this.dismiss_modal(window, cx);
        }))
        .child("×");
    Parts {
        title: div()
            .text_sm()
            .text_color(body_text)
            .child(tr!("settings.settings_modal.settings")),
        search: searchable.then(|| Input::new(&settings.search_input).into_any_element()),
        lookup: shows_lookup(settings)
            .then(|| keybindings::lookup_controls(settings, cx).into_any_element()),
        modified: searchable.then(|| modified::filter_button(settings, cx).into_any_element()),
        close: close.into_any_element(),
    }
    .layout(compact)
    .flex_shrink_0()
    .pb_2()
    .border_b_1()
    .border_color(theme.border)
}

struct Parts {
    title: Div,
    search: Option<AnyElement>,
    lookup: Option<AnyElement>,
    modified: Option<AnyElement>,
    close: AnyElement,
}

impl Parts {
    /// Everything in one row or, when `compact`, the search and the lookup below the rest.
    fn layout(self, compact: bool) -> Div {
        let row = || div().flex().flex_row().items_center().justify_between();
        if !compact {
            return row()
                .gap_3()
                .child(
                    self.title
                        .flex_shrink_0()
                        .w(navigation::NAV_WIDTH)
                        .max_w(relative(0.4)),
                )
                .children(
                    self.search
                        .map(|search| div().flex_1().min_w(px(0.0)).child(search)),
                )
                .children(self.lookup)
                .children(self.modified)
                .child(self.close);
        }
        let second_row = self.search.is_some() || self.lookup.is_some();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                row()
                    .gap_2()
                    .child(self.title.flex_1().min_w(px(0.0)).truncate())
                    .children(self.modified)
                    .child(self.close),
            )
            .when(second_row, |header| {
                header.child(
                    row()
                        .flex_wrap()
                        .gap_2()
                        .children(self.search.map(|search| {
                            div().flex_1().min_w(rems(SEARCH_MIN_REMS)).child(search)
                        }))
                        .children(self.lookup),
                )
            })
    }
}

#[cfg(test)]
mod tests;
