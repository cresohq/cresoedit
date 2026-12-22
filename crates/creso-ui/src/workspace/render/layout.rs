//! Workspace layout and resize handlers for the editor and side panels.

use creso_core::{AppConfig, SidebarPosition};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    Axis, Context, Div, DragMoveEvent, InteractiveElement, IntoElement, ParentElement,
    StyleRefinement, Styled, div, px,
};

use super::CresoWorkspace;
use crate::agent_panel::AgentPanelLayout;
use crate::resize_handle::{ResizeCallbacks, resize_handle, resized};
use creso_ui_shared::drag::TerminalResizeDrag;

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

    fn render_center_column(
        &self,
        reserve_traffic_lights: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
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
            center_column = center_column.child(Self::render_diff_pane(
                diff_view,
                &self.git.diff_header,
                reserve_traffic_lights,
                cx,
            ));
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
        let center_column = self.render_center_column(reserve_editor_traffic_lights, cx);

        let mut main_row = Self::render_workspace_row();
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
                    ResizablePanel::Sidebar,
                    true,
                    border_color,
                    accent_color,
                    cx,
                ));
        } else if show_agent_dock && agent_dock_side == SidebarPosition::Left {
            main_row = main_row
                .child(agent_dock())
                .child(Self::render_dock_resizer(
                    ResizablePanel::AgentDock,
                    true,
                    border_color,
                    accent_color,
                    cx,
                ));
        }

        main_row = main_row.child(center_column);

        // Mount right-side panel last (always opposite the left panel).
        if self.config.sidebar_visible && self.config.sidebar_position == SidebarPosition::Right {
            main_row = main_row
                .child(Self::render_dock_resizer(
                    ResizablePanel::Sidebar,
                    false,
                    border_color,
                    accent_color,
                    cx,
                ))
                .child(self.mounted_sidebar());
        } else if show_agent_dock && agent_dock_side == SidebarPosition::Right {
            main_row = main_row
                .child(Self::render_dock_resizer(
                    ResizablePanel::AgentDock,
                    false,
                    border_color,
                    accent_color,
                    cx,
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

    fn render_workspace_row() -> gpui_kit::Stateful<Div> {
        div()
            .id("workspace-main-row")
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
    }

    /// The handle between the sidebar or the Agent Dock and the editor. `on_left` is the
    /// panel's side, so moving the handle away from that edge makes the panel wider.
    fn render_dock_resizer(
        panel: ResizablePanel,
        on_left: bool,
        border_color: gpui_kit::Hsla,
        accent_color: gpui_kit::Hsla,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let id = match panel {
            ResizablePanel::Sidebar => "sidebar-resize-handle",
            ResizablePanel::AgentDock => "agent-dock-resize-handle",
        };
        let (start, resize, end) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        resize_handle(
            id,
            Axis::Horizontal,
            border_color,
            accent_color,
            ResizeCallbacks {
                start: Box::new(move |cx| {
                    start
                        .upgrade()
                        .map_or(0.0, |this| panel.width(&this.read(cx).config))
                }),
                resize: Box::new(move |start, travel, window, cx| {
                    let _ = resize.update(cx, |this, cx| {
                        let width = resized(start, travel, on_left, this.config.ui_scale);
                        let old = panel.width(&this.config);
                        if (panel.set_width(&mut this.config, width) - old).abs() > f32::EPSILON {
                            this.sync_terminal_grid_size(window, cx);
                            cx.notify();
                        }
                    });
                }),
                end: Box::new(move |cx| {
                    let _ = end.update(cx, |this, cx| this.persist_config_async(cx));
                }),
            },
        )
    }
}

/// A side panel whose width a handle changes.
#[derive(Clone, Copy)]
enum ResizablePanel {
    Sidebar,
    AgentDock,
}

impl ResizablePanel {
    const fn width(self, config: &AppConfig) -> f32 {
        match self {
            Self::Sidebar => config.sidebar_width,
            Self::AgentDock => config.agent_dock_width,
        }
    }

    /// Stores `width` (clamped) and returns the stored width.
    const fn set_width(self, config: &mut AppConfig, width: f32) -> f32 {
        match self {
            Self::Sidebar => config.set_sidebar_width(width),
            Self::AgentDock => config.set_agent_dock_width(width),
        }
    }
}
