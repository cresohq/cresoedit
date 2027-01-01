//! Workspace mode choices on the welcome page.
use super::CresoWorkspace;
use creso_kit::assets::IconName;
use creso_kit::component::{ActiveTheme, Icon, Sizable};
use creso_kit::{
    Context, Div, InteractiveElement, ParentElement, Stateful, StatefulInteractiveElement, Styled,
    div, prelude::FluentBuilder as _,
};

pub(super) fn mode_card(
    current: bool,
    simple: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> Stateful<Div> {
    let theme = cx.theme();
    let selected = current == simple;
    let (id, icon, title, description) = if simple {
        (
            "start-chat",
            IconName::MessageSquare,
            tr!("workspace.status_bar.simple_mode"),
            tr!("onboarding.onboarding.simple_description"),
        )
    } else {
        (
            "start-editor",
            IconName::FileCode,
            tr!("workspace.status_bar.full_mode"),
            tr!("onboarding.onboarding.full_description"),
        )
    };
    div()
        .id(id)
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(if selected {
            theme.primary
        } else {
            theme.border
        })
        .bg(if selected {
            theme.sidebar_accent
        } else {
            theme.popover
        })
        .cursor_pointer()
        .when(!selected, |card| card.hover(|s| s.bg(theme.secondary)))
        .on_click(cx.listener(move |ws, _, window, cx| {
            ws.config.agent_fullscreen_start = simple;
            ws.agent_fullscreen_open = simple || ws.is_away();
            ws.choose_view(simple, window, cx);
            cx.notify();
        }))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_sm()
                .font_weight(creso_kit::FontWeight::SEMIBOLD)
                .child(Icon::new(icon).small())
                .child(div().flex_1().child(title))
                .when(selected, |row| {
                    row.child(Icon::new(IconName::Check).small())
                }),
        )
        .child(
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(description),
        )
}
