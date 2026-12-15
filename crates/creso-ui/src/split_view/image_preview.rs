use crate::workspace::render_cx::RenderCx;
use std::path::PathBuf;

use crate::preview_toolbar::{PreviewToolbar, ZoomControls};
use crate::workspace::{CresoWorkspace, ImageViewMode, ImageViewerState};
use creso_core::{Document, DocumentId, ImageToolbarPosition, PaneId, format_image_size_label};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Selectable, Sizable};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ObjectFit,
    ParentElement, PinchEvent, ScrollDelta, ScrollEvent, StatefulInteractiveElement, Styled,
    StyledImage, div, img, px, relative,
};

impl CresoWorkspace {
    pub(crate) fn zoom_image_in(&mut self, doc_id: DocumentId, cx: &mut Context<'_, Self>) {
        self.image_viewers.entry(doc_id).or_default().zoom_in();
        cx.notify();
    }

    pub(crate) fn zoom_image_out(&mut self, doc_id: DocumentId, cx: &mut Context<'_, Self>) {
        self.image_viewers.entry(doc_id).or_default().zoom_out();
        cx.notify();
    }

    pub(crate) fn adjust_image_zoom(
        &mut self,
        doc_id: DocumentId,
        delta: f32,
        cx: &mut Context<'_, Self>,
    ) {
        self.image_viewers
            .entry(doc_id)
            .or_default()
            .adjust_zoom(delta);
        cx.notify();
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
            self.render_image_preview_canvas(doc_id, zoom, cx)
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
            || (String::from("Image"), String::from("—")),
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
                    .label("Preview")
                    .selected(!show_code)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_image_view_mode(doc_id, ImageViewMode::Preview, window, cx);
                    }))
                    .into_any_element(),
                Button::new(("img-mode-code", doc_id.raw()))
                    .xsmall()
                    .ghost()
                    .label("Code")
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
                "Reset zoom to fit",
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
                    .label(format!("Edit in {}", choice.title))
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

    fn render_image_preview_canvas(
        &self,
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
        let image = fitted_image(path, doc_id, image_scale);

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
                    ScrollDelta::Lines(pt) | ScrollDelta::Pages(pt) if pt.y < 0.0 => {
                        ImageViewerState::ZOOM_STEP
                    }
                    ScrollDelta::Lines(pt) | ScrollDelta::Pages(pt) if pt.y > 0.0 => {
                        -ImageViewerState::ZOOM_STEP
                    }
                    ScrollDelta::Lines(_) | ScrollDelta::Pages(_) => 0.0,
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
