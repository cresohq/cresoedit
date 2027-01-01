//! Workspace layout and resize handlers for the editor and side panels.

use creso_core::{AppConfig, SidebarPosition};
use creso_kit::component::ActiveTheme;
use creso_kit::{
    Axis, Context, Div, DragMoveEvent, InteractiveElement, IntoElement, ParentElement,
    StyleRefinement, Styled, div, px, rems,
};

use super::CresoWorkspace;
use crate::split_view::TAB_BAR_REMS;
use crate::window_chrome::{
    buttons_above_modal, has_traffic_lights, left_corner, panel_strip_height, right_corner,
};
use crate::window_frame::{CornerRows, HeldCorners, TopRow};
use creso_ui_chat::{AGENT_BAR_REMS, AgentPanelLayout};
use creso_ui_git::git_panel::diff_view::HEADER_HEIGHT as DIFF_HEADER_HEIGHT;
use creso_ui_shared::drag::TerminalResizeDrag;
use creso_ui_shared::resize_handle::{ResizeCallbacks, resize_handle, resized};

impl CresoWorkspace {
    fn corner_rows(&self) -> CornerRows {
        CornerRows::of(
            self.shows_sidebar().then_some(self.config.sidebar_position),
            (self.chat().places().has_dock()).then(|| self.config.agent_dock_position()),
        )
    }

    /// The upper window corners the bar above the center area holds: those no side panel covers.
    /// macOS hides the traffic lights of a fullscreen window, so its left corner is free then.
    pub(crate) fn center_corners(&self, is_fullscreen: bool) -> HeldCorners {
        let mut corners = self.corner_rows().center();
        if has_traffic_lights() {
            corners.left &= !is_fullscreen;
        } else if self.dirty_guard_shown() {
            // The banner above the center area holds them instead.
            corners = HeldCorners::default();
        }
        corners
    }

    /// Whether the banner that asks about unsaved changes covers the top of the center area.
    fn dirty_guard_shown(&self) -> bool {
        self.modal
            .pending_close
            .is_some_and(|id| self.tabs.document(id).is_some())
    }

    /// `banner` as the top row of the center area. Where the window has no title bar, it holds the
    /// upper corners the bar below it would hold; the traffic lights just lie over it.
    fn banner_row(&self, banner: Div, cx: &Context<'_, Self>) -> Div {
        if has_traffic_lights() {
            return banner;
        }
        let corners = self.corner_rows().center();
        let height = rems(TAB_BAR_REMS);
        div()
            .flex()
            .flex_row()
            .w_full()
            .flex_shrink_0()
            .bg(cx.theme().secondary)
            .children(
                left_corner(corners.left, &self.status.window_frame, cx)
                    .map(|corner| corner.h(height)),
            )
            .child(banner.flex_1().min_w_0())
            .children(
                right_corner(corners.right, &self.status.window_frame, cx)
                    .map(|corner| corner.h(height)),
            )
    }

    /// The window buttons above an open modal, if the app draws them.
    pub(in crate::workspace) fn render_buttons_above_modal(
        &self,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        if self.modal.active.is_none() && self.chat_wiring.state.option_picker.is_none() {
            return None;
        }
        let rows = self.corner_rows();
        let height = |row| match row {
            TopRow::Sidebar => panel_strip_height(),
            TopRow::Dock => rems(AGENT_BAR_REMS).into(),
            TopRow::Center if self.dirty_guard_shown() => rems(TAB_BAR_REMS).into(),
            TopRow::Center if self.agent_fullscreen_open => rems(AGENT_BAR_REMS).into(),
            TopRow::Center if self.git.active_diff.is_some() => px(DIFF_HEADER_HEIGHT).into(),
            TopRow::Center => rems(TAB_BAR_REMS).into(),
        };
        buttons_above_modal(
            (height(rows.left), height(rows.right)),
            &self.status.window_frame,
            cx,
        )
    }

    fn render_center_column(
        &self,
        corners: HeldCorners,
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
            center_column = center_column.child(self.banner_row(banner, cx));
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
                corners,
                &self.status.window_frame,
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

        if self.terminal_open && !self.agent_fullscreen_open {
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

    /// Tells the agent panel where it is and what it shows. Every frame does; whoever focuses
    /// something in the panel does so before, so that the next frame has it already.
    pub(in crate::workspace) fn mount_agent_panel(
        &mut self,
        is_fullscreen: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let places = self.chat().places();
        let overview = places
            .overview
            .then(|| creso_kit::AnyView::from(self.navigation.overview.clone()));
        let layout = if places.agent {
            Some(AgentPanelLayout::Fullscreen {
                corners: self.center_corners(is_fullscreen),
                overview,
                terminal: self.terminal_open.then(|| {
                    (
                        self.terminal.clone().into(),
                        px(self.config.terminal_height * self.config.ui_scale),
                    )
                }),
            })
        } else if places.has_dock() {
            Some(AgentPanelLayout::Dock {
                window_fullscreen: is_fullscreen,
                overview,
            })
        } else {
            None
        };
        let dock_width = self.config.agent_dock_width * self.config.ui_scale;
        self.with_chat(cx, |chat, cx| {
            chat.mount_agent_panel(layout, dock_width, cx);
        });
    }

    pub(in crate::workspace) fn render_main_horizontal_area(
        &mut self,
        is_fullscreen: bool,
        cx: &mut Context<'_, Self>,
    ) -> impl IntoElement {
        let show_agent_dock = self.chat().places().has_dock();
        let show_sidebar = self.shows_sidebar();
        let agent_dock_side = self.config.agent_dock_position();
        let corners = self.center_corners(is_fullscreen);
        let agent_dock_width = self.config.agent_dock_width * self.config.ui_scale;
        self.mount_agent_panel(is_fullscreen, cx);
        let center_column = self.render_center_column(corners, cx);

        let mut main_row = Self::render_workspace_row();
        let theme = cx.theme();
        let border_color = theme.border;
        let accent_color = theme.primary;

        // Keep the panel's outer size independent of its streaming content.
        let agent_dock = || {
            self.agent_panel.clone().cached(
                StyleRefinement::default()
                    .w(px(agent_dock_width))
                    .h_full()
                    .flex_shrink_0(),
            )
        };

        // Mount left-side panel first (either Sidebar or mirrored Agent Dock).
        if show_sidebar && self.config.sidebar_position == SidebarPosition::Left {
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
        if show_sidebar && self.config.sidebar_position == SidebarPosition::Right {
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

    fn render_workspace_row() -> creso_kit::Stateful<Div> {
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
        border_color: creso_kit::Hsla,
        accent_color: creso_kit::Hsla,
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
