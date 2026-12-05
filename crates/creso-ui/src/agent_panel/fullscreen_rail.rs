//! Fullscreen AI Workspace chat sidebar: pinned rail or collapsed hover-to-peek overlay.

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px, rems,
};

use super::AgentPanelView;

/// Width of the pinned rail and the peek overlay.
const RAIL_WIDTH_REMS: f32 = 16.0;
/// Invisible strip along the left edge that reveals a collapsed rail on hover.
const PEEK_EDGE_WIDTH_PX: f32 = 8.0;

impl AgentPanelView {
    /// Lays out the rail beside `stage`, or the stage alone with a hover edge when collapsed.
    pub(super) fn render_fullscreen_body(&self, stage: Div, cx: &Context<'_, Self>) -> Div {
        let body = div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .w_full();

        if !self.state.config.rail_collapsed {
            return body.child(self.render_fullscreen_rail(cx)).child(stage);
        }

        let peek = self.rail_peek;
        body.child(
            // Fallback close: the overlay occludes the stage, so moves here are outside it.
            stage.on_mouse_move(cx.listener(|this, _, _, cx| this.set_rail_peek(false, cx))),
        )
        .child(
            div()
                .id("ai-full-rail-peek-edge")
                // Keeps the stage's close-on-move fallback from firing on the opening move.
                .occlude()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(px(PEEK_EDGE_WIDTH_PX))
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.set_rail_peek(true, cx);
                    }
                })),
        )
        .when(peek, |body| body.child(self.render_rail_peek_overlay(cx)))
    }

    /// Topbar button that pins or collapses the chat sidebar.
    pub(super) fn render_rail_toggle_button(&self) -> impl IntoElement {
        let collapsed = self.state.config.rail_collapsed;
        Button::new("ai-full-rail-toggle-btn")
            .xsmall()
            .ghost()
            .icon(
                Icon::new(if collapsed {
                    LucideIcon::PanelLeftOpen
                } else {
                    LucideIcon::PanelLeftClose
                })
                .xsmall(),
            )
            .tooltip(if collapsed {
                "Pin chat sidebar (hover the left edge to peek)"
            } else {
                "Collapse chat sidebar"
            })
            .on_click(self.workspace_listener(|this, _, window, cx| {
                this.toggle_agent_rail_collapsed(window, cx);
            }))
    }

    fn set_rail_peek(&mut self, peek: bool, cx: &mut Context<'_, Self>) {
        if self.rail_peek != peek {
            self.rail_peek = peek;
            cx.notify();
        }
    }

    /// Floating copy of the rail. Its transparent margin covers the hover edge, so the
    /// overlay opens under the pointer and closes once the pointer leaves it.
    fn render_rail_peek_overlay(&self, cx: &Context<'_, Self>) -> AnyElement {
        let theme = cx.theme();
        div()
            .id("ai-full-rail-peek")
            .occlude()
            .absolute()
            .left_0()
            .top_0()
            .bottom_0()
            .p_1p5()
            .flex()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered {
                    this.set_rail_peek(false, cx);
                }
            }))
            .child(
                self.render_fullscreen_rail(cx)
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg(),
            )
            .into_any_element()
    }

    fn render_fullscreen_rail(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let visible = self.visible_agent_sessions(cx);
        let archived_count = self.visible_archived_chats(cx).len();

        let mut active_list = div().flex().flex_col().gap_1().child(
            div()
                .text_xs()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(muted)
                .child(format!("ACTIVE ({})", visible.len())),
        );

        if visible.is_empty() {
            active_list = active_list.child(
                div()
                    .py_1()
                    .text_xs()
                    .text_color(muted)
                    .child("Start an agent above to begin."),
            );
        } else {
            for state in visible {
                active_list = active_list.child(self.render_agent_session_tab(state, true, cx));
            }
        }

        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(rems(RAIL_WIDTH_REMS))
            .h_full()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.border)
            .p_2p5()
            .gap_3()
            .child(self.render_stage_switcher(cx))
            .child(active_list)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .gap_1p5()
                    .pt_2()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(muted)
                            .child(Icon::new(LucideIcon::Inbox).xsmall())
                            .child(format!("ARCHIVE ({archived_count})")),
                    )
                    .child(self.render_workspace_archive_list("full", cx)),
            )
    }
}
