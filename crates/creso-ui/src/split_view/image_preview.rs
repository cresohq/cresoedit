use crate::workspace::render_cx::RenderCx;
use std::path::PathBuf;

use crate::workspace::{CresoWorkspace, ImageViewMode, ImageViewerState};
use creso_core::{Document, DocumentId, ImageToolbarPosition, PaneId, format_image_size_label};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Selectable, Sizable};
use gpui_kit::{
    AnyElement, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ObjectFit,
    ParentElement, PinchEvent, ScrollDelta, ScrollEvent, StatefulInteractiveElement, Styled,
    StyledImage, div, img, px, relative, rems,
};

impl CresoWorkspace {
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
            self.render_image_preview_canvas(pane_id, doc_id, zoom, cx)
        };
        let toolbar = self.render_image_toolbar(doc_id, is_svg, show_code, zoom, cx);
        let annotation_controls =
            self.render_image_annotation_controls(doc_id, toolbar_at_bottom, cx);
        let resize_controls = viewer.and_then(|viewer| {
            let edit = viewer.edit.as_ref()?;
            let preview = edit.preview.as_ref()?;
            edit.resize.as_ref()?.render(
                preview.image.size(),
                preview.image.format(),
                edit.exporting,
                toolbar_at_bottom,
                cx,
            )
        });

        let mut pane = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .size_full()
            .bg(theme.background);

        if toolbar_at_bottom {
            pane = pane
                .child(body)
                .children(resize_controls)
                .children(annotation_controls)
                .child(toolbar);
        } else {
            pane = pane
                .child(toolbar)
                .children(resize_controls)
                .children(annotation_controls)
                .child(body);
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
        let theme = cx.theme();
        let toolbar_at_bottom = self.config.image_toolbar_position == ImageToolbarPosition::Bottom;
        let (name, size_label) = self.tabs.document(doc_id).map_or_else(
            || (String::from("Image"), String::from("—")),
            |doc| {
                (
                    doc.display_name(),
                    format_image_size_label(doc.pixel_size(), doc.byte_size()),
                )
            },
        );

        let mut row = div()
            .id(("image-toolbar", doc_id.raw()))
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .border_color(theme.border)
            .bg(theme.secondary)
            .text_xs()
            .text_color(theme.muted_foreground)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.open_image_toolbar_context_menu(event.position, window, cx);
                }),
            );
        row = if toolbar_at_bottom {
            row.border_t_1()
        } else {
            row.border_b_1()
        };

        if is_svg {
            row = row
                .child(
                    Button::new(("img-mode-preview", doc_id.raw()))
                        .xsmall()
                        .ghost()
                        .label("Preview")
                        .selected(!show_code)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_image_view_mode(doc_id, ImageViewMode::Preview, window, cx);
                        })),
                )
                .child(
                    Button::new(("img-mode-code", doc_id.raw()))
                        .xsmall()
                        .ghost()
                        .label("Code")
                        .selected(show_code)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_image_view_mode(doc_id, ImageViewMode::Code, window, cx);
                        })),
                )
                .child(div().w(px(1.0)).h(rems(1.0)).mx_1().bg(theme.border));
        }

        if !show_code {
            row = row.children(Self::render_image_zoom_controls(doc_id, zoom, cx));
        }

        row.children(self.render_image_actions(doc_id, cx))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(name),
            )
            .child(div().flex_shrink_0().child(size_label))
    }

    fn render_image_zoom_controls(
        doc_id: DocumentId,
        zoom: f32,
        cx: &RenderCx<'_>,
    ) -> [AnyElement; 4] {
        let zoom_pct = f64::from(zoom).mul_add(100.0, 0.0).round();
        let zoom_label = format!("{zoom_pct}%");
        [
            Button::new(("img-zoom-out", doc_id.raw()))
                .xsmall()
                .ghost()
                .label("−")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.zoom_image_out(doc_id, cx);
                }))
                .into_any_element(),
            Button::new(("img-zoom-reset", doc_id.raw()))
                .xsmall()
                .ghost()
                .label(zoom_label)
                .tooltip("Reset zoom to fit")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.reset_image_zoom(doc_id, cx);
                }))
                .into_any_element(),
            Button::new(("img-zoom-in", doc_id.raw()))
                .xsmall()
                .ghost()
                .label("+")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.zoom_image_in(doc_id, cx);
                }))
                .into_any_element(),
            div()
                .w(px(1.0))
                .h(rems(1.0))
                .mx_1()
                .bg(cx.theme().border)
                .into_any_element(),
        ]
    }

    fn render_image_preview_canvas(
        &self,
        pane_id: PaneId,
        doc_id: DocumentId,
        zoom: f32,
        cx: &RenderCx<'_>,
    ) -> AnyElement {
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
                .child("Image path unavailable.")
                .into_any_element();
        };

        let zoom = if zoom.is_finite() && zoom > 0.0 {
            zoom
        } else {
            1.0
        };
        // Frame is at least the viewport so zoom-out stays centered; when zoomed in it grows
        // and the scroll parent flex-centers it so the initial view is middle, not top-left.
        let frame_scale = zoom.max(1.0);
        let image_scale = zoom / frame_scale;
        let editing_preview = self
            .image_viewers
            .get(&doc_id)
            .and_then(|viewer| viewer.edit.as_ref())
            .filter(|edit| edit.resize.is_none())
            .and_then(|edit| edit.preview.as_ref());
        let image = editing_preview.map_or_else(
            || fitted_image(path, doc_id, image_scale),
            |preview| Self::render_image_edit_canvas(pane_id, doc_id, preview, image_scale, cx),
        );

        div()
            .id(("image-preview-scroll", doc_id.raw()))
            .flex()
            .items_center()
            .justify_center()
            .flex_1()
            .min_h(px(0.0))
            .size_full()
            .overflow_scroll()
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                let delta = match event.delta {
                    // Scroll up / wheel away → zoom in (negative y on macOS-style deltas).
                    ScrollDelta::Lines(pt) if pt.y < 0.0 => ImageViewerState::ZOOM_STEP,
                    ScrollDelta::Lines(pt) if pt.y > 0.0 => -ImageViewerState::ZOOM_STEP,
                    ScrollDelta::Lines(_) => 0.0,
                    // Trackpad: ~80px of travel ≈ one toolbar step.
                    ScrollDelta::Pixels(pt) => {
                        let pixels = f32::from(pt.y);
                        if pixels.abs() < 1.0 {
                            0.0
                        } else {
                            -pixels / 320.0
                        }
                    }
                };
                if delta != 0.0 {
                    this.adjust_image_zoom(doc_id, delta, cx);
                    cx.stop_propagation();
                }
            }))
            .on_pinch(cx.listener(move |this, event: &PinchEvent, _, cx| {
                // PinchEvent.delta is a fractional scale change (e.g. 0.1 ≈ +10%).
                let delta = event.delta
                    * this
                        .image_viewers
                        .get(&doc_id)
                        .map_or(1.0, |viewer| viewer.zoom);
                if delta != 0.0 {
                    this.adjust_image_zoom(doc_id, delta, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .w(relative(frame_scale))
                    .h(relative(frame_scale))
                    .min_w(relative(frame_scale))
                    .min_h(relative(frame_scale))
                    .p_4()
                    .child(image),
            )
            .into_any_element()
    }
}

fn fitted_image(path: PathBuf, doc_id: DocumentId, scale: f32) -> AnyElement {
    img(path)
        .id(("image-preview", doc_id.raw()))
        .object_fit(ObjectFit::Contain)
        .w(relative(scale))
        .h(relative(scale))
        .into_any_element()
}
