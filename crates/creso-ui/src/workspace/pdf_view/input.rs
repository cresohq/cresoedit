//! Scrolling, zooming, page navigation, mouse selection, and undo/redo.

use gpui_kit::{
    Context, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, ScrollEvent, Window, px,
};

use super::edits::{EditError, Turn};
use super::selection::{Selection, TextPoint, hit_caret, word_at};
use super::{PdfView, layout, render};

impl PdfView {
    pub(super) fn on_scroll(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let delta = event.delta.pixel_delta(px(24.0));
        if event.modifiers.secondary(cx) {
            let factor = (1.0 + f32::from(delta.y) / 300.0).clamp(0.5, 2.0);
            self.zoom_to(self.view.zoom * factor, Some(event.position), cx);
            cx.stop_propagation();
            return;
        }
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        self.scroll_to(self.view.scroll.0 - dx, self.view.scroll.1 - dy, cx);
        cx.stop_propagation();
    }

    pub(super) fn on_pinch(
        &mut self,
        event: &PinchEvent,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.zoom_to(
            self.view.zoom * (1.0 + event.delta),
            Some(event.position),
            cx,
        );
        cx.stop_propagation();
    }

    /// Scrolls to an offset (clamped); renders follow the new visible pages.
    pub(super) fn scroll_to(&mut self, x: f32, y: f32, cx: &mut Context<'_, Self>) {
        let before = self.view.scroll;
        self.view.scroll = (x, y);
        self.clamp_scroll();
        if self.view.scroll != before {
            self.request_visible(cx);
            cx.notify();
        }
    }

    pub(super) fn scroll_by_page(&mut self, pages: f32, cx: &mut Context<'_, Self>) {
        let step = self.view.viewport_size().1 * 0.9;
        self.scroll_to(
            self.view.scroll.0,
            pages.mul_add(step, self.view.scroll.1),
            cx,
        );
    }

    /// Scrolls so display page `index` starts at the top.
    pub(super) fn go_to_page(&mut self, index: usize, cx: &mut Context<'_, Self>) {
        let sizes = self.display_sizes();
        let top = self
            .view
            .layout(self.edit_revision, &sizes)
            .scroll_to_page(index);
        self.scroll_to(self.view.scroll.0, top, cx);
    }

    /// Display index of the page in the middle of the viewport.
    pub(super) fn current_page(&mut self) -> usize {
        let sizes = self.display_sizes();
        let (scroll, viewport) = (self.view.scroll.1, self.view.viewport_size().1);
        self.view
            .layout(self.edit_revision, &sizes)
            .current_page(scroll, viewport)
    }

    /// Sets the zoom, keeping the point under `anchor` (a window position) in place.
    pub(super) fn zoom_to(
        &mut self,
        zoom: f32,
        anchor: Option<gpui_kit::Point<gpui_kit::Pixels>>,
        cx: &mut Context<'_, Self>,
    ) {
        let zoom = layout::clamp_zoom(zoom);
        if (zoom - self.view.zoom).abs() < f32::EPSILON {
            return;
        }
        let [left, top, width, height] = self.view.viewport;
        let (ax, ay) = anchor.map_or((width / 2.0, height / 2.0), |point| {
            (f32::from(point.x) - left, f32::from(point.y) - top)
        });
        let ratio = zoom / self.view.zoom;
        let (scroll_x, scroll_y) = self.view.scroll;
        self.view.zoom = zoom;
        self.view.fit_width = false;
        self.view.scroll = (
            (scroll_x + ax).mul_add(ratio, -ax),
            (scroll_y + ay).mul_add(ratio, -ay),
        );
        self.clamp_scroll();
        self.request_visible(cx);
        cx.notify();
    }

    pub(super) fn zoom_step(&mut self, zoom_in: bool, cx: &mut Context<'_, Self>) {
        self.zoom_to(render::next_zoom(self.view.zoom, zoom_in), None, cx);
    }

    pub(super) fn fit_width(&mut self, cx: &mut Context<'_, Self>) {
        let page = self.current_page();
        let sizes = self.display_sizes();
        self.view.zoom = layout::fit_width_zoom(&sizes, self.view.viewport_size().0);
        self.view.fit_width = true;
        self.go_to_page(page, cx);
        self.request_visible(cx);
        cx.notify();
    }

    pub(super) fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.focus(window, cx);
        let Some((index, point)) = self.page_point_at(event.position) else {
            return;
        };
        if event.modifiers.secondary(cx) {
            // ⌘-click picks pages for the page tools without opening the Pages panel.
            if !self.selected_pages.remove(&index) {
                self.selected_pages.insert(index);
            }
            self.selection = None;
            cx.notify();
            return;
        }
        if !event.modifiers.shift {
            self.selected_pages.clear();
        }
        self.selected_highlight = self.highlight_at(index, point);
        if self.selected_highlight.is_some() {
            self.selection = None;
            cx.notify();
            return;
        }
        self.enable_text(cx);
        let Some(source) = self.source_at(index) else {
            return;
        };
        let Some(chars) = self.text.pages.get(&source).cloned() else {
            // The text arrives shortly; the next press selects.
            self.selection = None;
            cx.notify();
            return;
        };
        let Some(caret) = hit_caret(&chars, point) else {
            self.selection = None;
            cx.notify();
            return;
        };
        let point = TextPoint { page: index, caret };
        self.selection = Some(match event.click_count {
            2 => {
                let word = word_at(&chars, caret);
                Selection {
                    anchor: TextPoint {
                        page: index,
                        caret: word.start,
                    },
                    head: TextPoint {
                        page: index,
                        caret: word.end,
                    },
                }
            }
            count if count >= 3 => Selection {
                anchor: TextPoint {
                    page: index,
                    caret: 0,
                },
                head: TextPoint {
                    page: index,
                    caret: chars.len(),
                },
            },
            _ if event.modifiers.shift => Selection {
                anchor: self.selection.map_or(point, |selection| selection.anchor),
                head: point,
            },
            _ => Selection::caret(point),
        });
        self.dragging = event.click_count < 2;
        cx.notify();
    }

    pub(super) fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.dragging || event.pressed_button != Some(gpui_kit::MouseButton::Left) {
            return;
        }
        let Some((index, point)) = self.page_point_at(event.position) else {
            return;
        };
        let Some(source) = self.source_at(index) else {
            return;
        };
        let Some(caret) = self
            .text
            .pages
            .get(&source)
            .and_then(|chars| hit_caret(chars, point))
        else {
            self.enable_text(cx);
            return;
        };
        if let Some(selection) = self.selection.as_mut() {
            let head = TextPoint { page: index, caret };
            if selection.head != head {
                selection.head = head;
                cx.notify();
            }
        }
    }

    pub(super) const fn on_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) {
        self.dragging = false;
    }

    /// The new highlight under a page point, if any.
    fn highlight_at(&self, index: usize, (x, y): (f32, f32)) -> Option<u64> {
        let source = self.source_at(index)?;
        self.edits
            .highlights_on(source)
            .find(|highlight| {
                highlight
                    .quads
                    .iter()
                    .any(|[x0, y0, x1, y1]| x >= *x0 && x <= *x1 && y >= *y0 && y <= *y1)
            })
            .map(|highlight| highlight.id)
    }

    pub(super) fn undo(&mut self, cx: &mut Context<'_, Self>) {
        if self.editable() && self.edits.undo() {
            self.after_edit(cx);
        }
    }

    pub(super) fn redo(&mut self, cx: &mut Context<'_, Self>) {
        if self.editable() && self.edits.redo() {
            self.after_edit(cx);
        }
    }

    /// Edits are allowed while open and not saving.
    pub(super) fn editable(&self) -> bool {
        self.phase == super::Phase::Open && !self.saving
    }

    /// Pages the page tools act on: the selected pages, or the current page.
    pub(super) fn target_pages(&mut self) -> Vec<usize> {
        if self.selected_pages.is_empty() {
            vec![self.current_page()]
        } else {
            self.selected_pages.iter().copied().collect()
        }
    }

    pub(super) fn rotate_pages(&mut self, turn: Turn, cx: &mut Context<'_, Self>) {
        if !self.editable() {
            return;
        }
        let pages = self.target_pages();
        if self.edits.rotate(&pages, turn).is_ok() {
            self.after_edit(cx);
        }
    }

    pub(super) fn delete_pages(&mut self, cx: &mut Context<'_, Self>) {
        if !self.editable() {
            return;
        }
        let pages = self.target_pages();
        match self.edits.delete(&pages) {
            Ok(()) => {
                self.selected_pages.clear();
                self.after_edit(cx);
            }
            Err(EditError::LastPage) => {
                self.banner = Some(render::Banner::error(
                    "A PDF needs at least one page.".into(),
                    false,
                ));
                cx.notify();
            }
            Err(EditError::Nothing) => {}
        }
    }

    /// Delete key: removes the selected new highlight, else the selected pages.
    pub(super) fn delete_selected(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(id) = self.selected_highlight.take() {
            if self.editable() && self.edits.remove_highlight(id).is_ok() {
                self.after_edit(cx);
            }
            return;
        }
        if !self.selected_pages.is_empty() {
            self.delete_pages(cx);
        }
    }

    /// Escape: clears the highlight, text, and page selection.
    pub(super) fn escape(&mut self, cx: &mut Context<'_, Self>) {
        self.selected_highlight = None;
        self.selection = None;
        self.selected_pages.clear();
        self.text.select_all_pending = false;
        cx.notify();
    }
}
