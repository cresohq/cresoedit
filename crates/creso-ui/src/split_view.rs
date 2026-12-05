//! Multi-pane Drag & Drop `SplitView` (horizontal & vertical) with per-pane tab bars,
//! live drop-zone previews, and draggable split dividers.

mod image_annotation;
mod image_preview;
mod image_selection;
mod layout;
mod pane;
mod pane_body;
mod pane_view;

use std::path::PathBuf;

use creso_core::{DocumentId, DropZone, PaneId, SplitAxis, SplitNode, detect_drop_zone};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, AppContext, Context, Div, DragMoveEvent, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, px, relative,
};

use crate::workspace::CresoWorkspace;
use crate::workspace::render_cx::RenderCx;
use layout::split_ratio_at;
pub(crate) use pane_view::PaneView;
use pane_view::{shown_in_earlier_pane, top_left_pane};

/// Drag payload emitted when dragging one or more files from the sidebar explorer.
#[derive(Debug, Clone)]
pub(crate) struct DraggedSidebarFiles {
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) label: String,
}

/// Drag payload emitted when dragging an open tab from any pane's tab bar.
#[derive(Debug, Clone)]
pub(crate) struct DraggedEditorTab {
    pub(crate) source_pane: PaneId,
    pub(crate) doc_id: DocumentId,
    pub(crate) label: String,
}

/// Drag token for resizing a split container divider.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SplitResizeDrag {
    pub(crate) split_id: u64,
    pub(crate) axis: SplitAxis,
}

/// Drag token for resizing the sidebar width.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SidebarResizeDrag;

/// Drag token for resizing the bottom terminal height.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TerminalResizeDrag;

/// Minimal invisible view used as the drag visual for resize handles.
pub(crate) struct EmptyDragView;

impl Render for EmptyDragView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("EmptyDragView");
        div()
    }
}

/// Floating pill preview rendered under the cursor while dragging a file or tab.
pub(crate) struct DragBadgeView {
    label: String,
}

impl DragBadgeView {
    pub(crate) fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
        }
    }
}

impl Render for DragBadgeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("DragBadgeView");
        let theme = cx.theme();
        div()
            .px_2p5()
            .py_1()
            .rounded_md()
            .bg(theme.popover)
            .border_1()
            .border_color(theme.primary)
            .text_xs()
            .text_color(theme.popover_foreground)
            .shadow_md()
            .child(self.label.clone())
    }
}

/// Active drag-over preview target rendered on top of the hovered pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DragHoverTarget {
    pub(crate) pane_id: PaneId,
    pub(crate) zone: DropZone,
}

impl CresoWorkspace {
    /// Creates views for new panes and drops those of closed panes.
    pub(crate) fn sync_pane_views(&mut self, cx: &mut Context<'_, Self>) {
        let ids = self.layout.all_pane_ids();
        let views = &mut self.tab_bar.pane_views;
        if views.len() == ids.len() && ids.iter().all(|id| views.contains_key(id)) {
            return;
        }
        views.retain(|id, _| ids.contains(id));
        let workspace = cx.weak_entity();
        for pane_id in ids {
            views.entry(pane_id).or_insert_with(|| {
                let workspace = workspace.clone();
                cx.new(|_| PaneView { workspace, pane_id })
            });
        }
    }

    pub(super) fn pane_view(&self, pane_id: PaneId) -> Option<&gpui_kit::Entity<PaneView>> {
        self.tab_bar.pane_views.get(&pane_id)
    }

    pub(super) fn render_pane_view(
        &self,
        pane_id: PaneId,
        is_fullscreen: bool,
        cx: &RenderCx<'_>,
    ) -> AnyElement {
        let Some(pane) = self.layout.pane(pane_id) else {
            return div().size_full().into_any_element();
        };
        let root = self.layout.root();
        let reserve_traffic_lights =
            self.reserve_editor_traffic_lights(is_fullscreen) && top_left_pane(root) == pane_id;
        let duplicate = pane
            .active_doc
            .is_some_and(|doc| shown_in_earlier_pane(root, pane_id, doc));
        self.render_editor_pane(pane, reserve_traffic_lights, duplicate, cx)
    }

    /// Renders the recursive split-pane tree. Each pane is its own retained [`PaneView`].
    pub(crate) fn render_split_editor_tree(&self, cx: &Context<'_, Self>) -> AnyElement {
        render_span!("render_split_editor_tree");
        self.render_split_node(self.layout.root(), cx)
    }

    fn render_split_node(&self, node: &SplitNode, cx: &Context<'_, Self>) -> AnyElement {
        match node {
            SplitNode::Leaf(pane) => self.pane_view(pane.id).map_or_else(
                // `sync_pane_views` runs before every render; this only guards a missed sync.
                || gpui_kit::div().into_any_element(),
                // Cached: a pane is rebuilt only when it or something it read is notified, not
                // because the workspace around it rendered again.
                |view| {
                    view.clone()
                        .cached(gpui_kit::StyleRefinement::default().size_full())
                        .into_any_element()
                },
            ),
            SplitNode::Split {
                id,
                axis,
                ratio,
                first,
                second,
            } => {
                let first_el = self.render_split_node(first, cx);
                let second_el = self.render_split_node(second, cx);
                Self::render_split_container(*id, *axis, *ratio, first_el, second_el, cx)
            }
        }
    }

    fn render_split_container(
        split_id: u64,
        axis: SplitAxis,
        first_ratio: f32,
        first_el: AnyElement,
        second_el: AnyElement,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let second_ratio = 1.0 - first_ratio;
        let theme = cx.theme();
        let border_color = theme.border;
        let accent_color = theme.primary;
        let divider = match axis {
            SplitAxis::Vertical => div()
                .id(("split-resize-handle", split_id))
                .flex()
                .items_center()
                .justify_center()
                .w(px(6.0))
                .h_full()
                .flex_shrink_0()
                .cursor_col_resize()
                .hover(move |s| s.bg(accent_color.opacity(0.25)))
                .on_drag(SplitResizeDrag { split_id, axis }, |_, _, _, cx| {
                    cx.new(|_| EmptyDragView)
                })
                .child(div().w(px(1.0)).h_full().bg(border_color)),
            SplitAxis::Horizontal => div()
                .id(("split-resize-handle", split_id))
                .flex()
                .items_center()
                .justify_center()
                .h(px(6.0))
                .w_full()
                .flex_shrink_0()
                .cursor_row_resize()
                .hover(move |s| s.bg(accent_color.opacity(0.25)))
                .on_drag(SplitResizeDrag { split_id, axis }, |_, _, _, cx| {
                    cx.new(|_| EmptyDragView)
                })
                .child(div().h(px(1.0)).w_full().bg(border_color)),
        };

        let mut container = div()
            .id(("split-container", split_id))
            .flex()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .size_full()
            .on_drag_move::<SplitResizeDrag>(cx.listener(
                move |this, event: &DragMoveEvent<SplitResizeDrag>, _, cx| {
                    this.handle_split_divider_drag(split_id, event, cx);
                },
            ));

        let (first_wrap, second_wrap) = match axis {
            SplitAxis::Vertical => {
                container = container.flex_row();
                (
                    Self::wrap_vertical_child(first_ratio, first_el),
                    Self::wrap_vertical_child(second_ratio, second_el),
                )
            }
            SplitAxis::Horizontal => {
                container = container.flex_col();
                (
                    Self::wrap_horizontal_child(first_ratio, first_el),
                    Self::wrap_horizontal_child(second_ratio, second_el),
                )
            }
        };

        container
            .child(first_wrap)
            .child(divider)
            .child(second_wrap)
            .into_any_element()
    }

    fn wrap_vertical_child(ratio: f32, child: AnyElement) -> Div {
        div()
            .flex()
            .flex_col()
            .w(relative(ratio))
            .min_w(px(80.0))
            .h_full()
            .overflow_hidden()
            .child(child)
    }

    fn wrap_horizontal_child(ratio: f32, child: AnyElement) -> Div {
        div()
            .flex()
            .flex_col()
            .h(relative(ratio))
            .min_h(px(80.0))
            .w_full()
            .overflow_hidden()
            .child(child)
    }

    fn handle_split_divider_drag(
        &mut self,
        split_id: u64,
        event: &DragMoveEvent<SplitResizeDrag>,
        cx: &mut Context<'_, Self>,
    ) {
        let drag = event.drag(cx);
        if drag.split_id != split_id {
            return;
        }
        let position = event.event.position - event.bounds.origin;
        let size = event.bounds.size;
        if let Some(next_ratio) = split_ratio_at(
            drag.axis,
            (f32::from(position.x), f32::from(position.y)),
            (f32::from(size.width), f32::from(size.height)),
        ) && self.layout.set_split_ratio(split_id, next_ratio)
        {
            cx.notify();
        }
    }

    pub(super) fn update_pane_drag_hover(
        &mut self,
        pane_id: PaneId,
        bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
        pos: gpui_kit::Point<gpui_kit::Pixels>,
        cx: &mut Context<'_, Self>,
    ) {
        let inside = bounds.contains(&pos);
        if !inside {
            if self
                .tab_bar
                .drag_hover
                .is_some_and(|h| h.pane_id == pane_id)
            {
                self.tab_bar.drag_hover = None;
                cx.notify();
            }
            return;
        }

        let rel_x = f32::from(pos.x - bounds.origin.x);
        let rel_y = f32::from(pos.y - bounds.origin.y);
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        let zone = detect_drop_zone(rel_x, rel_y, width, height);
        let next = Some(DragHoverTarget { pane_id, zone });
        if self.tab_bar.drag_hover != next {
            self.tab_bar.drag_hover = next;
            cx.notify();
        }
    }
}
