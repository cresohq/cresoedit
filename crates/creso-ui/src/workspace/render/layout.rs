//! Workspace layout and resize handlers for the editor and side panels.

use creso_core::SidebarPosition;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AppContext, Context, Div, DragMoveEvent, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, StyleRefinement, Styled, div, px,
};

use super::CresoWorkspace;
use crate::agent_panel::{AgentDockResizeDrag, AgentPanelLayout};
use crate::split_view::{EmptyDragView, SidebarResizeDrag, TerminalResizeDrag};

impl CresoWorkspace {
    /// Whether the editor's top-left corner sits under the macOS window controls: no left panel
    /// (sidebar or agent dock) covers that corner and the window is not fullscreen.
    pub(crate) fn reserve_editor_traffic_lights(&self, is_fullscreen: bool) -> bool {
        let show_agent_dock = self.config.agent_dock_visible && !self.agent_fullscreen_open;
        let left_panel_visible = (self.config.sidebar_visible
            && self.config.sidebar_position == SidebarPosition::Left)
            || (show_agent_dock && self.config.agent_dock_position() == SidebarPosition::Left);
        crate::window_chrome::has_traffic_lights() && !is_fullscreen && !left_panel_visible
    }

    fn render_center_column(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let mut center_column = div()
            .id("center-editor-terminal-col")
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .overflow_hidden()
            .on_drag_move::<TerminalResizeDrag>(cx.listener(
                |this, event: &DragMoveEvent<TerminalResizeDrag>, window, cx| {
                    let scale = this.config.ui_scale.max(0.5);
                    let raw_height = f32::from(event.bounds.bottom() - event.event.position.y);
                    this.config.set_terminal_height(raw_height / scale);
                    this.sync_terminal_grid_size(window, cx);
                    cx.notify();
                },
            ))
            .on_drop::<TerminalResizeDrag>(cx.listener(|this, _, _, cx| {
                this.persist_config_async(cx);
            }));

        if let Some(pending_id) = self.modal.pending_close
            && let Some(banner) = self.render_dirty_guard_banner(pending_id, cx)
        {
            center_column = center_column.child(banner);
        }

        if self.agent_fullscreen_open {
            center_column = center_column.child(
                self.agent_panel.clone().cached(
                    StyleRefinement::default()
                        .flex_1()
                        .min_h(px(0.0))
                        .size_full(),
                ),
            );
        } else if let Some(diff_view) = &self.git.active_diff {
            center_column =
                center_column.child(Self::render_diff_pane(diff_view, &self.git.diff_header, cx));
        } else {
            center_column = center_column.child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .size_full()
                    .child(self.render_split_editor_tree(cx)),
            );
        }

        if self.terminal_open {
            center_column = center_column.child(
                self.terminal.clone().cached(
                    StyleRefinement::default()
                        .w_full()
                        .h(px(self.config.terminal_height * self.config.ui_scale))
                        .flex_shrink_0(),
                ),
            );
        }

        center_column
    }

    pub(in crate::workspace) fn render_main_horizontal_area(
        &mut self,
        is_fullscreen: bool,
        cx: &mut Context<'_, Self>,
    ) -> impl IntoElement {
        let show_agent_dock = self.config.agent_dock_visible && !self.agent_fullscreen_open;
        let agent_dock_side = self.config.agent_dock_position();
        let reserve_editor_traffic_lights = self.reserve_editor_traffic_lights(is_fullscreen);
        let agent_layout = if self.agent_fullscreen_open {
            Some(AgentPanelLayout::Fullscreen {
                reserve_traffic_lights: reserve_editor_traffic_lights,
            })
        } else if show_agent_dock {
            Some(AgentPanelLayout::Dock {
                window_fullscreen: is_fullscreen,
            })
        } else {
            None
        };
        self.mount_agent_panel(agent_layout, cx);
        let center_column = self.render_center_column(cx);

        let mut main_row = Self::render_resizable_workspace_row(cx);
        let theme = cx.theme();
        let border_color = theme.border;
        let accent_color = theme.primary;

        // Keep the panel's outer size independent of its streaming content.
        let agent_dock = || {
            self.agent_panel.clone().cached(
                StyleRefinement::default()
                    .w(px(self.config.agent_dock_width * self.config.ui_scale))
                    .h_full()
                    .flex_shrink_0(),
            )
        };

        // Mount left-side panel first (either Sidebar or mirrored Agent Dock).
        if self.config.sidebar_visible && self.config.sidebar_position == SidebarPosition::Left {
            main_row = main_row
                .child(self.mounted_sidebar())
                .child(Self::render_dock_resizer(
                    "sidebar-resize-handle",
                    SidebarResizeDrag,
                    border_color,
                    accent_color,
                ));
        } else if show_agent_dock && agent_dock_side == SidebarPosition::Left {
            main_row = main_row
                .child(agent_dock())
                .child(Self::render_dock_resizer(
                    "agent-dock-resize-handle",
                    AgentDockResizeDrag,
                    border_color,
                    accent_color,
                ));
        }

        main_row = main_row.child(center_column);

        // Mount right-side panel last (always opposite the left panel).
        if self.config.sidebar_visible && self.config.sidebar_position == SidebarPosition::Right {
            main_row = main_row
                .child(Self::render_dock_resizer(
                    "sidebar-resize-handle",
                    SidebarResizeDrag,
                    border_color,
                    accent_color,
                ))
                .child(self.mounted_sidebar());
        } else if show_agent_dock && agent_dock_side == SidebarPosition::Right {
            main_row = main_row
                .child(Self::render_dock_resizer(
                    "agent-dock-resize-handle",
                    AgentDockResizeDrag,
                    border_color,
                    accent_color,
                ))
                .child(agent_dock());
        }

        main_row
    }

    /// The retained sidebar view, laid out at the configured width without measuring it.
    fn mounted_sidebar(&self) -> impl IntoElement {
        self.sidebar_view.clone().cached(
            StyleRefinement::default()
                .w(px(self.config.sidebar_width * self.config.ui_scale))
                .h_full()
                .flex_shrink_0(),
        )
    }

    fn render_resizable_workspace_row(cx: &Context<'_, Self>) -> gpui_kit::Stateful<Div> {
        div()
            .id("workspace-main-row")
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .on_drag_move::<SidebarResizeDrag>(cx.listener(
                |this, event: &DragMoveEvent<SidebarResizeDrag>, window, cx| {
                    let scale = this.config.ui_scale.max(0.5);
                    let raw_width = match this.config.sidebar_position {
                        SidebarPosition::Left => {
                            f32::from(event.event.position.x - event.bounds.origin.x)
                        }
                        SidebarPosition::Right => {
                            f32::from(event.bounds.right() - event.event.position.x)
                        }
                    };
                    this.config.set_sidebar_width(raw_width / scale);
                    this.sync_terminal_grid_size(window, cx);
                    cx.notify();
                },
            ))
            .on_drop::<SidebarResizeDrag>(cx.listener(|this, _, _, cx| {
                this.persist_config_async(cx);
            }))
            .on_drag_move::<AgentDockResizeDrag>(cx.listener(
                |this, event: &DragMoveEvent<AgentDockResizeDrag>, window, cx| {
                    let scale = this.config.ui_scale.max(0.5);
                    let raw_width = match this.config.agent_dock_position() {
                        SidebarPosition::Left => {
                            f32::from(event.event.position.x - event.bounds.origin.x)
                        }
                        SidebarPosition::Right => {
                            f32::from(event.bounds.right() - event.event.position.x)
                        }
                    };
                    this.config.set_agent_dock_width(raw_width / scale);
                    this.sync_terminal_grid_size(window, cx);
                    cx.notify();
                },
            ))
            .on_drop::<AgentDockResizeDrag>(cx.listener(|this, _, _, cx| {
                this.persist_config_async(cx);
            }))
    }

    fn render_dock_resizer<D: 'static>(
        id: &'static str,
        drag: D,
        border_color: gpui_kit::Hsla,
        accent_color: gpui_kit::Hsla,
    ) -> impl IntoElement {
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .w(px(6.0))
            .h_full()
            .flex_shrink_0()
            .cursor_col_resize()
            .hover(move |s| s.bg(accent_color.opacity(0.25)))
            .on_drag(drag, |_, _, _, cx| cx.new(|_| EmptyDragView))
            .child(div().w(px(1.0)).h_full().bg(border_color))
    }
}
