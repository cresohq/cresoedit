//! Mouse selection, scrollback scrolling, and Cmd/Ctrl-click links inside the terminal canvas.
//!
//! Programs that asked for the mouse get it first (see [`super::mouse_report`]).

use creso_terminal::{TerminalCellPos, TerminalSelectionRange, TerminalSnapshot};
use gpui_kit::{
    Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollEvent,
    Window,
};

use super::grid::clamp_f32_to_scroll_lines;
use super::mouse_report::{PressRoute, wheel_lines};
use super::{SELECTION_DRAG_THRESHOLD, TerminalView, TerminalViewEvent, urls};

impl TerminalView {
    pub(super) fn cell_at_pointer(
        &self,
        position: Point<Pixels>,
        snapshot: &TerminalSnapshot,
    ) -> Option<TerminalCellPos> {
        let bounds = self.canvas_bounds.get()?;
        let local = position - bounds.origin;
        let metrics = self.grid_metrics();
        Some(metrics.cell_at(
            f32::from(local.x),
            f32::from(local.y),
            snapshot.num_rows,
            snapshot.num_cols,
        ))
    }

    pub(super) fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match self.press_route(event) {
            PressRoute::Program => {
                if self.report_mouse_down(event, cx) {
                    self.focus_handle.focus(window, cx);
                    cx.stop_propagation();
                    return;
                }
            }
            PressRoute::ContextMenu => {
                self.focus_handle.focus(window, cx);
                cx.stop_propagation();
                self.open_canvas_context_menu(event.position, window, cx);
                return;
            }
            PressRoute::Terminal => {}
        }
        if event.button != MouseButton::Left {
            return;
        }
        self.focus_handle.focus(window, cx);
        let Some(snapshot) = self.active_frame().map(|frame| &frame.snapshot) else {
            return;
        };
        let Some(cell) = self.cell_at_pointer(event.position, snapshot) else {
            return;
        };
        // Cmd/Ctrl-click opens URLs or `file:line[:col]` paths immediately.
        if event.modifiers.secondary(cx)
            && !event.modifiers.alt
            && event.click_count == 1
            && let Some(target) = urls::link_at_cell(snapshot, cell)
        {
            match target {
                urls::TerminalLinkTarget::Url(url) => {
                    tracing::debug!(%url, "opening terminal URL");
                    cx.open_url(&url);
                }
                urls::TerminalLinkTarget::File {
                    raw_path,
                    line,
                    column,
                } => {
                    let project_root = self.layout.project_root.clone();
                    cx.spawn_in(window, async move |this, cx| {
                        let resolved = cx
                            .background_executor()
                            .spawn(
                                #[expect(
                                    clippy::disallowed_methods,
                                    reason = "runs on the background executor"
                                )]
                                async move {
                                    let candidate = urls::resolve_terminal_file_path(
                                        &raw_path,
                                        project_root.as_deref(),
                                    );
                                    candidate.is_file().then_some(candidate)
                                },
                            )
                            .await;
                        if let Some(path) = resolved {
                            tracing::debug!(?path, line, column, "opening terminal file link");
                            let _ = this.update(cx, |_, cx| {
                                cx.emit(TerminalViewEvent::OpenFile { path, line, column });
                            });
                        }
                    })
                    .detach();
                }
            }
            self.clear_selection();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        self.selection = Some(TerminalSelectionRange::new(cell, cell));
        self.selecting = true;
        self.selection_pointer_origin = Some(event.position);
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.report_mouse_move(event) || !self.selecting || !event.dragging() {
            return;
        }
        let Some(snapshot) = self.active_frame().map(|frame| &frame.snapshot) else {
            return;
        };
        let Some(origin) = self.selection_pointer_origin else {
            return;
        };
        let dx = f32::from(event.position.x - origin.x).abs();
        let dy = f32::from(event.position.y - origin.y).abs();
        if dx <= SELECTION_DRAG_THRESHOLD && dy <= SELECTION_DRAG_THRESHOLD {
            return;
        }
        let Some(cell) = self.cell_at_pointer(event.position, snapshot) else {
            return;
        };
        if let Some(selection) = &mut self.selection
            && selection.head != cell
        {
            selection.head = cell;
            cx.notify();
        }
    }

    pub(super) fn handle_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.report_mouse_up(event) {
            cx.stop_propagation();
            return;
        }
        if event.button != MouseButton::Left || !self.selecting {
            return;
        }
        let click_cell = self
            .active_frame()
            .and_then(|frame| self.cell_at_pointer(event.position, &frame.snapshot));
        if let Some(cell) = click_cell
            && let Some(selection) = &mut self.selection
        {
            selection.head = cell;
        }
        self.selecting = false;
        self.selection_pointer_origin = None;
        let is_plain_click = self.selection.is_some_and(TerminalSelectionRange::is_empty);
        if is_plain_click {
            self.selection = None;
            if let (Some(snap), Some(cell)) =
                (self.active_frame().map(|frame| &frame.snapshot), click_cell)
                && let Some(urls::TerminalLinkTarget::Url(url)) = urls::link_at_cell(snap, cell)
            {
                tracing::debug!(%url, "opening terminal URL");
                cx.open_url(&url);
            }
        }
        cx.notify();
    }

    pub(super) fn handle_scroll(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.report_scroll(event) {
            cx.stop_propagation();
            return;
        }
        let Some(session) = self.active_session().cloned() else {
            return;
        };
        let delta_lines = clamp_f32_to_scroll_lines(wheel_lines(&event.delta));
        if delta_lines != 0 {
            session.scroll_by(delta_lines);
            if !self.selecting && self.selection.take().is_some() {
                cx.notify();
            }
        }
    }
}
