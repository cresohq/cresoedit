use crate::workspace::render_cx::RenderCx;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use crate::preview_toolbar::{PreviewToolbar, ZoomControls};
use crate::workspace::{CresoWorkspace, ImageViewMode, ImageViewerState};
use creso_core::{Document, DocumentId, ImageToolbarPosition, PaneId, format_image_size_label};
use creso_kit::base::ElementExt as _;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Selectable, Sizable};
use creso_kit::prelude::FluentBuilder as _;
use creso_kit::{
    AnyElement, Bounds, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement, PinchEvent, Pixels, Point, ScrollEvent,
    Styled, StyledImage, div, img, px, relative,
};

/// Pixels per line of a line-based scroll wheel.
const SCROLL_LINE: f32 = 40.0;
/// Share of the preview area a fitted image fills; the rest is its margin.
const IMAGE_SHARE: f32 = 0.96;

impl CresoWorkspace {
    pub(crate) fn zoom_image_in(&mut self, doc_id: DocumentId, cx: &mut Context<'_, Self>) {
        self.image_viewers.entry(doc_id).or_default().zoom_in();
        cx.notify();
    }

    pub(crate) fn zoom_image_out(&mut self, doc_id: DocumentId, cx: &mut Context<'_, Self>) {
        self.image_viewers.entry(doc_id).or_default().zoom_out();
        cx.notify();
    }

    /// Applies pointer input to the image's view and redraws only when it changed something.
    fn update_image_view(
        &mut self,
        doc_id: DocumentId,
        cx: &mut Context<'_, Self>,
        change: impl FnOnce(&mut ImageViewerState) -> bool,
    ) {
        if change(self.image_viewers.entry(doc_id).or_default()) {
            cx.notify();
        }
    }

    pub(crate) fn reset_image_zoom(&mut self, doc_id: DocumentId, cx: &mut Context<'_, Self>) {
        self.image_viewers.entry(doc_id).or_default().reset_zoom();
        cx.notify();
    }

    pub(super) fn render_image_document(
        &self,
        pane_id: PaneId,
        doc_id: DocumentId,
        cx: &RenderCx<'_>,
    ) -> AnyElement {
        let theme = cx.theme();
        let viewer = self.image_viewers.get(&doc_id);
        let zoom = viewer.map_or(1.0, |viewer| viewer.zoom);
        let is_svg = self.tabs.document(doc_id).is_some_and(Document::is_svg);
        let show_code = is_svg && viewer.is_some_and(|viewer| viewer.mode == ImageViewMode::Code);
        let toolbar_at_bottom = self.config.image_toolbar_position == ImageToolbarPosition::Bottom;

        let body = if show_code {
            self.render_text_editor_body(pane_id, doc_id, cx)
        } else {
            self.render_image_preview_canvas(doc_id, cx)
        };
        let toolbar = self.render_image_toolbar(doc_id, is_svg, show_code, zoom, cx);

        let mut pane = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .size_full()
            .bg(theme.background);

        if toolbar_at_bottom {
            pane = pane.child(body).child(toolbar);
        } else {
            pane = pane.child(toolbar).child(body);
        }

        pane.into_any_element()
    }

    fn render_image_toolbar(
        &self,
        doc_id: DocumentId,
        is_svg: bool,
        show_code: bool,
        zoom: f32,
        cx: &RenderCx<'_>,
    ) -> impl IntoElement {
        let toolbar_at_bottom = self.config.image_toolbar_position == ImageToolbarPosition::Bottom;
        let (name, size_label) = self.tabs.document(doc_id).map_or_else(
            || {
                (
                    String::from(tr!("app.image_preview.image")),
                    String::from("—"),
                )
            },
            |doc| {
                (
                    doc.display_name(),
                    format_image_size_label(doc.pixel_size(), doc.byte_size()),
                )
            },
        );
        let leading = is_svg.then(|| {
            [
                Button::new(("img-mode-preview", doc_id.raw()))
                    .xsmall()
                    .ghost()
                    .label(tr!("app.image_preview.preview"))
                    .selected(!show_code)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_image_view_mode(doc_id, ImageViewMode::Preview, window, cx);
                    }))
                    .into_any_element(),
                Button::new(("img-mode-code", doc_id.raw()))
                    .xsmall()
                    .ghost()
                    .label(tr!("app.image_preview.code"))
                    .selected(show_code)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_image_view_mode(doc_id, ImageViewMode::Code, window, cx);
                    }))
                    .into_any_element(),
                crate::preview_toolbar::separator(cx),
            ]
        });
        let zoom_controls = (!show_code).then(|| {
            ZoomControls::new(
                doc_id.raw(),
                zoom,
                tr!("app.image_preview.reset_zoom_to_fit"),
                cx.listener(move |this, _, _, cx| this.zoom_image_out(doc_id, cx)),
                cx.listener(move |this, _, _, cx| this.reset_image_zoom(doc_id, cx)),
                cx.listener(move |this, _, _, cx| this.zoom_image_in(doc_id, cx)),
            )
        });
        PreviewToolbar::new(
            ("image-toolbar", doc_id.raw()),
            toolbar_at_bottom,
            name,
            size_label,
        )
        .leading(leading.into_iter().flatten())
        .zoom(zoom_controls)
        .actions(self.render_image_editor_buttons(doc_id, cx))
        .render(cx)
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, event: &MouseDownEvent, window, cx| {
                this.open_image_toolbar_context_menu(event.position, window, cx);
            }),
        )
    }

    /// One button per extension editor that opens this image (Open With, one click away).
    /// Nothing without such an extension.
    fn render_image_editor_buttons(
        &self,
        doc_id: DocumentId,
        cx: &RenderCx<'_>,
    ) -> Vec<AnyElement> {
        let Some(path) = self.tabs.document(doc_id).and_then(Document::path) else {
            return Vec::new();
        };
        crate::workspace::custom_editor::workspace::matching_editors(self, path)
            .into_iter()
            .enumerate()
            .map(|(index, choice)| {
                let path = path.to_path_buf();
                Button::new(("image-open-editor", index))
                    .xsmall()
                    .ghost()
                    .label(tr!("app.image_preview.edit_in", choice = choice.title))
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        crate::workspace::custom_editor::workspace::open_with(
                            ws,
                            path.clone(),
                            choice.clone(),
                            window,
                            cx,
                        );
                    }))
                    .into_any_element()
            })
            .collect()
    }

    fn render_image_preview_canvas(&self, doc_id: DocumentId, cx: &RenderCx<'_>) -> AnyElement {
        let theme = cx.theme();
        let Some(path) = self
            .tabs
            .document(doc_id)
            .and_then(|doc| doc.path().map(PathBuf::from))
        else {
            return div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr!("app.image_preview.image_path_unavailable"))
                .into_any_element();
        };

        let (zoom, pan) = self
            .image_viewers
            .get(&doc_id)
            .map_or((1.0, (0.0, 0.0)), |viewer| (viewer.zoom, viewer.pan));
        // Written when this element is laid out, read by its own listeners.
        let area = Rc::new(Cell::new(Bounds::default()));
        let measured = area.clone();
        let (scroll_area, pinch_area, press_area) = (area.clone(), area.clone(), area.clone());

        div()
            .id(("image-preview-area", doc_id.raw()))
            .debug_selector(|| "image-preview-area".into())
            .relative()
            .flex_1()
            .min_h(px(0.0))
            .size_full()
            .overflow_hidden()
            .when(zoom > 1.0, Styled::cursor_grab)
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                cx.stop_propagation();
                let area = scroll_area.get();
                let delta = event.delta.pixel_delta(px(SCROLL_LINE));
                this.update_image_view(doc_id, cx, |view| {
                    if delta.x.abs() > delta.y.abs() {
                        view.pan_by(delta.x / area.size.width, 0.0)
                    } else {
                        view.zoom_by_scroll(f32::from(delta.y), fraction_of(area, event.position))
                    }
                });
            }))
            .on_pinch(cx.listener(move |this, event: &PinchEvent, _, cx| {
                cx.stop_propagation();
                let anchor = fraction_of(pinch_area.get(), event.position);
                this.update_image_view(doc_id, cx, |view| {
                    // The delta is a fractional scale change (0.1 = +10%).
                    view.zoom_to(view.zoom * (1.0 + event.delta), anchor)
                });
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, _| {
                    let at = fraction_of(press_area.get(), event.position);
                    this.image_viewers.entry(doc_id).or_default().start_drag(at);
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                let at = fraction_of(area.get(), event.position);
                this.update_image_view(doc_id, cx, |view| {
                    if event.pressed_button == Some(MouseButton::Left) {
                        view.drag_to(at)
                    } else {
                        // Released outside the window.
                        view.end_drag();
                        false
                    }
                });
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseUpEvent, _, _| this.end_image_drag(doc_id)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseUpEvent, _, _| this.end_image_drag(doc_id)),
            )
            .child(
                div()
                    .absolute()
                    .left(relative((1.0 - zoom) / 2.0 + pan.0))
                    .top(relative((1.0 - zoom) / 2.0 + pan.1))
                    .w(relative(zoom))
                    .h(relative(zoom))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(fitted_image(path, doc_id)),
            )
            .on_prepaint(move |bounds, _, _| measured.set(bounds))
            .into_any_element()
    }

    fn end_image_drag(&mut self, doc_id: DocumentId) {
        if let Some(viewer) = self.image_viewers.get_mut(&doc_id) {
            viewer.end_drag();
        }
    }
}

/// `position` (a window point) as a fraction of `area`; not finite before the first layout.
fn fraction_of(area: Bounds<Pixels>, position: Point<Pixels>) -> (f32, f32) {
    (
        (position.x - area.origin.x) / area.size.width,
        (position.y - area.origin.y) / area.size.height,
    )
}

/// The margin scales with the zoom, so the point under the pointer stays exactly in place.
fn fitted_image(path: PathBuf, doc_id: DocumentId) -> AnyElement {
    img(path)
        .id(("image-preview", doc_id.raw()))
        .debug_selector(|| "image-preview".into())
        .object_fit(ObjectFit::Contain)
        .w(relative(IMAGE_SHARE))
        .h(relative(IMAGE_SHARE))
        .into_any_element()
}
