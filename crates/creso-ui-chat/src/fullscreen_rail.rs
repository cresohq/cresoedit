//! Chat sidebar of the agent view: pinned rail or collapsed hover-to-peek overlay.
//!
//! The rail lists the areas that are turned on, then the active chats newest first. The archive is
//! one row at the bottom until it is opened. Open, both lists scroll on their own: the active list
//! takes the height it needs up to half the rail, and the archive keeps the rest, so a long active
//! list never pushes the archive out of view.
//!
//! While the rail is collapsed, the open chats show as a row of tabs above the chat (a setting).

use std::cell::RefCell;

use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Icon, Sizable, Theme};
use creso_kit::{
    AnyElement, App, Context, Div, Hsla, InteractiveElement, IntoElement, ParentElement,
    ScrollHandle, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
    relative, rems,
};

use super::chat_column::in_column;
use super::tab_strip::ChatTabStripView;
use super::{AgentPanelView, ChatCopy};
use creso_chats_client::project::newest_first;

/// Invisible strip that reveals a collapsed rail on hover.
const PEEK_EDGE_WIDTH_PX: f32 = 8.0;
/// Share of the rail's height the active list may take before it scrolls.
const ACTIVE_MAX_SHARE: f32 = 0.5;
/// Height the archive section asks for (header, filter bar, a few rows); in a short window it
/// shrinks together with the active list instead of being pushed out.
const ARCHIVE_BASIS_REMS: f32 = 12.0;

/// Scroll state of the rail's active chat list.
#[derive(Default)]
pub(super) struct RailScroll {
    scroll: ScrollHandle,
    /// The chat last scrolled into view, so the user's own scroll is kept until another chat is
    /// selected.
    revealed_chat: RefCell<Option<String>>,
}

impl RailScroll {
    /// How far the active chat list is scrolled down, for the render-count scenarios.
    #[cfg(all(feature = "test-support", not(target_os = "linux")))]
    pub(super) fn offset_for_perf(&self) -> creso_kit::Pixels {
        -self.scroll.offset().y
    }

    /// Scrolls the active list to `chat`'s row at `index` (see [`reveal_step`]).
    fn reveal(&self, chat: Option<&str>, index: Option<usize>) {
        let mut revealed = self.revealed_chat.borrow_mut();
        match reveal_step(revealed.as_deref(), chat, index) {
            Reveal::Keep => {}
            Reveal::Forget => *revealed = None,
            Reveal::ScrollTo(index) => {
                *revealed = chat.map(ToOwned::to_owned);
                self.scroll.scroll_to_item(index);
            }
        }
    }
}

/// What the active list does when the rail renders.
#[derive(Debug, PartialEq, Eq)]
enum Reveal {
    /// Leave the scroll and the remembered chat as they are.
    Keep,
    /// No chat is selected: forget the remembered one.
    Forget,
    /// Scroll to this row and remember the selected chat.
    ScrollTo(usize),
}

/// Brings the selected `chat` (its row at `index`) into view once, unless it is the `revealed`
/// chat already, so the user's own scroll is kept until another chat is selected. A chat without
/// a row yet is revealed once its row shows up.
fn reveal_step(revealed: Option<&str>, chat: Option<&str>, index: Option<usize>) -> Reveal {
    if revealed == chat {
        return Reveal::Keep;
    }
    match (chat, index) {
        (Some(_), Some(index)) => Reveal::ScrollTo(index),
        (Some(_), None) => Reveal::Keep,
        (None, _) => Reveal::Forget,
    }
}

/// Background and border of a chat row. A selected row gets the list selection surface; the
/// shown chat keeps its primary border (and, in the row, the bold title) either way.
pub(super) fn row_colors(
    is_active: bool,
    selected: bool,
    marked: bool,
    theme: &Theme,
) -> (Hsla, Hsla) {
    let bg = if selected {
        theme.sidebar_accent
    } else if is_active {
        theme.primary.opacity(0.28)
    } else if marked {
        mark_background(theme)
    } else {
        theme.transparent
    };
    let border = if is_active {
        theme.primary
    } else if selected {
        theme.primary.opacity(0.45)
    } else {
        theme.transparent
    };
    (bg, border)
}

/// The background of a marked chat's row.
pub fn mark_background(theme: &Theme) -> Hsla {
    theme.warning.opacity(0.16)
}

/// The line at the left edge of a marked chat's row. It lies over the row's padding, so a mark never
/// changes the row's size, and stays visible on the active and selected backgrounds.
pub fn mark_line(color: Hsla) -> Div {
    div()
        .absolute()
        .left_0()
        .top_0()
        .bottom_0()
        .w(px(3.0))
        .bg(color)
}

/// The place of the list of all projects below the header, in the sidebar and in the dock.
pub(super) fn overview_slot() -> creso_kit::StyleRefinement {
    creso_kit::StyleRefinement::default()
        .w_full()
        .flex_1()
        .min_h(px(0.0))
}

impl AgentPanelView {
    pub(super) fn rail_on_left(&self) -> bool {
        self.state.config.dock_side == creso_core::SidebarPosition::Left
    }

    /// The overview of all projects opens a collapsed sidebar for as long as it is shown.
    pub(super) const fn rail_is_collapsed(&self) -> bool {
        self.state.config.rail_collapsed && self.overview().is_none()
    }

    fn rail_resizer(&self, rem: creso_kit::Pixels, cx: &App) -> impl IntoElement + use<> {
        use creso_ui_shared::resize_handle::{ResizeCallbacks, resize_handle, resized};

        let start = self.workspace.clone();
        let resize = self.workspace.clone();
        let end = self.workspace.clone();
        let on_left = self.rail_on_left();
        resize_handle(
            "chat-rail-resize-handle",
            creso_kit::Axis::Horizontal,
            cx.theme().border,
            cx.theme().primary,
            ResizeCallbacks {
                start: Box::new(move |cx| {
                    start
                        .read(cx, |chat| chat.config().agent_rail_width)
                        .unwrap_or_default()
                }),
                resize: Box::new(move |start, travel, _, cx| {
                    let _ = resize.update(cx, |chat, cx| {
                        let width = resized(start, travel, on_left, f32::from(rem));
                        let old = chat.config().agent_rail_width;
                        let next = chat.config_mut().set_agent_rail_width(width);
                        if (next - old).abs() > f32::EPSILON {
                            chat.panel().update(cx, |panel, cx| {
                                panel.state.config.rail_width = next;
                                cx.notify();
                            });
                        }
                    });
                }),
                end: Box::new(move |cx| {
                    let _ = end.update(cx, |chat, cx| chat.save_config(cx));
                }),
            },
        )
    }

    /// Lays out the rail beside `stage`, or the stage alone with a hover edge when collapsed.
    pub(super) fn render_fullscreen_body(
        &self,
        stage: Div,
        rem: creso_kit::Pixels,
        cx: &Context<'_, Self>,
    ) -> Div {
        let body = div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .w_full();

        let stage = match &self.layout {
            Some(super::AgentPanelLayout::Fullscreen {
                terminal: Some((view, height)),
                ..
            }) => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h(px(0.0))
                        .overflow_hidden()
                        .child(stage),
                )
                .child(
                    view.clone().cached(
                        creso_kit::StyleRefinement::default()
                            .w_full()
                            .h(*height)
                            .flex_shrink_0(),
                    ),
                ),
            _ => stage,
        };
        if !self.rail_is_collapsed() {
            return body
                .when(!self.rail_on_left(), Styled::flex_row_reverse)
                .child(self.render_fullscreen_rail(rem, cx))
                .child(self.rail_resizer(rem, cx))
                .child(stage);
        }

        let peek = self.rail_peek;
        let stage = self.with_chat_tabs(stage, cx);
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
                .map(|edge| if self.rail_on_left() { edge.left_0() } else { edge.right_0() })
                .top_0()
                .bottom_0()
                .w(px(PEEK_EDGE_WIDTH_PX))
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.set_rail_peek(true, cx);
                    }
                })),
        )
        .when(peek, |body| {
            body.child(self.render_rail_peek_overlay(rem, cx))
        })
    }

    /// Puts the open chats as a row of tabs above `stage`, in line with the chat's column.
    fn with_chat_tabs(&self, stage: Div, cx: &Context<'_, Self>) -> Div {
        if !self.state.config.areas.chat_tabs || self.visible_agent_sessions(cx).is_empty() {
            return stage;
        }
        let tabs = self
            .tab_strip
            .clone()
            .cached(ChatTabStripView::compact_slot_style());
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .child(
                div()
                    .flex_shrink_0()
                    .px_6()
                    .pt_2()
                    .child(in_column(self.chat_column(), tabs)),
            )
            .child(stage.min_h(px(0.0)))
    }

    /// Topbar button that pins or collapses the chat sidebar.
    pub(super) fn render_rail_toggle_button(&self) -> impl IntoElement {
        let collapsed = self.rail_is_collapsed();
        Button::new("ai-full-rail-toggle-btn")
            .xsmall()
            .ghost()
            .icon(
                Icon::new(if collapsed {
                    LucideIcon::PanelLeftOpen
                } else {
                    LucideIcon::PanelLeftClose
                })
                .when(!self.rail_on_left(), |icon| {
                    icon.transform(creso_kit::Transformation::rotate(creso_kit::percentage(
                        0.5,
                    )))
                })
                .xsmall(),
            )
            .tooltip(creso_ui_shared::actions::shortcut_text(if collapsed {
                tr_template!("agents.fullscreen_rail.pin_chat_sidebar")
            } else {
                tr_template!("agents.fullscreen_rail.collapse_chat_sidebar")
            }))
            .on_click(self.workspace_listener(|this, _, window, cx| {
                this.toggle_chat_sidebar(window, cx);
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
    fn render_rail_peek_overlay(
        &self,
        rem: creso_kit::Pixels,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        div()
            .id("ai-full-rail-peek")
            .occlude()
            .absolute()
            .map(|rail| {
                if self.rail_on_left() {
                    rail.left_0()
                } else {
                    rail.right_0()
                }
            })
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
                self.render_fullscreen_rail(rem, cx)
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg(),
            )
            .into_any_element()
    }

    /// The active chats in the order the rail lists them (newest first).
    fn rail_sessions<'a>(&'a self, cx: &'a App) -> Vec<&'a ChatCopy> {
        newest_first(self.visible_agent_sessions(cx), |session| {
            session.opened_at_ms
        })
    }

    /// Chat ids of [`Self::rail_sessions`], for Shift-click ranges and bulk archive.
    pub(super) fn rail_chat_order(&self, cx: &App) -> Vec<String> {
        self.rail_sessions(cx)
            .into_iter()
            .map(|session| session.chat_id.clone())
            .collect()
    }

    fn render_fullscreen_rail(&self, rem: creso_kit::Pixels, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let collapsed = self.rail_is_collapsed();
        let rail = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(rems(self.state.config.rail_width))
            .when(!collapsed, |rail| rail.max_w(relative(0.45)))
            .h_full()
            .bg(theme.sidebar)
            .px_2p5()
            .pb_2p5()
            .pt_2()
            .gap_2()
            // While the sidebar is collapsed, the bar at the top has it.
            .when(!collapsed, |rail| {
                rail.child(self.render_navigation_header(cx))
            });
        if let Some(overview) = self.overview() {
            return rail.child(overview.clone().cached(overview_slot()));
        }
        let visible = self.rail_sessions(cx);
        let archived_count = self.visible_archived_chats(cx).len();

        let active_chat = self.state.active_chat_id.as_deref();
        self.rail_scroll.reveal(
            active_chat,
            visible
                .iter()
                .position(|session| Some(session.chat_id.as_str()) == active_chat),
        );

        let mut active_rows = div()
            .id("ai-full-rail-active-list")
            .debug_selector(|| String::from("ai-full-rail-active-list"))
            .flex()
            .flex_col()
            .flex_shrink(1.0)
            .min_h(px(0.0))
            .gap_1()
            .overflow_y_scroll()
            .track_scroll(&self.rail_scroll.scroll);
        if visible.is_empty() {
            active_rows = active_rows.child(
                div()
                    .py_1()
                    .text_xs()
                    .text_color(muted)
                    .child(tr!("agents.fullscreen_rail.start_an_agent_above_to_begin")),
            );
        } else {
            let selection = &self.state.rail_selection;
            let marks = selection.shows_marks(visible.iter().map(|s| s.chat_id.as_str()));
            for state in &visible {
                let selected = marks && selection.contains(&state.chat_id);
                active_rows = active_rows
                    .child(self.render_agent_session_tab(state, true, selected, rem, cx));
            }
        }
        let archive_open = self.rail_archive_open;
        let active_list = div()
            .flex()
            .flex_col()
            .flex_shrink(1.0)
            .min_h(px(0.0))
            // The archive's closed row stays at the bottom of the rail.
            .map(|list| {
                if archive_open {
                    list.max_h(relative(ACTIVE_MAX_SHARE))
                } else {
                    list.flex_grow(1.0)
                }
            })
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .pl_1p5()
                    .text_xs()
                    .font_weight(creso_kit::FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(tr!("agents.fullscreen_rail.chats"))
                    .children(self.render_next_chat_button(cx)),
            )
            .child(active_rows);

        let rail = rail.gap_3().child(self.render_chat_search_field());
        if self.chat_search_active {
            return rail.child(self.render_chat_search_results());
        }
        rail.children(self.render_stage_switcher(cx).map(Styled::flex_shrink_0))
            .child(active_list)
            .child(self.render_rail_archive(archived_count, cx))
    }

    /// The archive: one row with the number of chats that opens and closes the list below it.
    fn render_rail_archive(&self, archived_count: usize, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let open = self.rail_archive_open;
        let hover = theme.secondary_hover;
        let header = div()
            .id("ai-full-rail-archive")
            .debug_selector(|| String::from("ai-full-rail-archive"))
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .px_1p5()
            .py_1()
            .rounded_sm()
            .text_xs()
            .text_color(theme.muted_foreground)
            .cursor_pointer()
            .hover(move |row| row.bg(hover))
            .on_click(cx.listener(|this, _, _, cx| {
                this.rail_archive_open = !this.rail_archive_open;
                cx.notify();
            }))
            .child(
                Icon::new(if open {
                    LucideIcon::ChevronDown
                } else {
                    LucideIcon::ChevronRight
                })
                .xsmall(),
            )
            .child(div().flex_1().child(tr!("agents.dock.archive")))
            .child(archived_count.to_string());
        div()
            .flex()
            .flex_col()
            .min_h(px(0.0))
            .gap_1p5()
            .pt_2()
            .border_t_1()
            .border_color(theme.border)
            .child(header)
            .map(|archive| {
                if open {
                    archive
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .flex_basis(rems(ARCHIVE_BASIS_REMS))
                        .child(self.render_workspace_archive_list("full", cx))
                } else {
                    archive.flex_shrink_0()
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Reveal, reveal_step};

    #[test]
    fn a_newly_selected_chat_is_scrolled_into_view_once() {
        assert_eq!(reveal_step(None, Some("new"), Some(0)), Reveal::ScrollTo(0));
        assert_eq!(
            reveal_step(Some("old"), Some("new"), Some(3)),
            Reveal::ScrollTo(3)
        );
        // Later renders keep whatever the user scrolled to.
        assert_eq!(reveal_step(Some("new"), Some("new"), Some(0)), Reveal::Keep);
    }

    #[test]
    fn a_chat_without_a_row_yet_waits_for_its_row() {
        assert_eq!(reveal_step(Some("old"), Some("new"), None), Reveal::Keep);
        assert_eq!(
            reveal_step(Some("old"), Some("new"), Some(0)),
            Reveal::ScrollTo(0)
        );
    }

    #[test]
    fn no_selection_forgets_the_revealed_chat() {
        assert_eq!(reveal_step(Some("old"), None, None), Reveal::Forget);
        assert_eq!(reveal_step(None, None, None), Reveal::Keep);
    }
}
