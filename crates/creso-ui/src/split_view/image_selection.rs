use crate::workspace::render_cx::RenderCx;
use std::cell::Cell;
use std::rc::Rc;

use creso_core::{DocumentId, PaneId};
use creso_extensions::image_api::{
    Annotation, ImageSelection, ImageSize, RasterFormat, annotation_width,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::{
    AnyElement, BorderStyle, Bounds, Context, CursorStyle, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement,
    PathBuilder, Pixels, Point, Styled, StyledImage, Window, canvas, div, fill, img, outline,
    point, px, relative, rgb, size,
};

use crate::workspace::{CresoWorkspace, EditPreview};

impl CresoWorkspace {
    pub(super) fn render_image_actions(
        &self,
        doc_id: DocumentId,
        cx: &RenderCx<'_>,
    ) -> Vec<AnyElement> {
        if let Some(edit) = self
            .image_viewers
            .get(&doc_id)
            .and_then(|viewer| viewer.edit.as_ref())
        {
            let selection = edit.preview.as_ref().and_then(EditPreview::crop_selection);
            let label = if edit.exporting {
                Some("Saving…".into())
            } else if let Some(rect) = selection {
                Some(format!("{}×{} px · Drag edges", rect.width, rect.height))
            } else if edit.preview.is_none() {
                Some("Preparing image…".into())
            } else if edit.resize.is_none() {
                Some("Drag to draw".into())
            } else {
                None
            };
            let mut actions = vec![
                Button::new(("image-export", doc_id.raw()))
                    .xsmall()
                    .primary()
                    .label("Save Copy…")
                    .disabled(edit.exporting || edit.operation(cx).is_none())
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        ws.export_image_edit(doc_id, window, cx);
                    }))
                    .into_any_element(),
                Button::new(("image-cancel", doc_id.raw()))
                    .xsmall()
                    .ghost()
                    .label("Cancel")
                    .disabled(edit.exporting)
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        ws.cancel_image_edit(doc_id, cx);
                    }))
                    .into_any_element(),
            ];
            if let Some(label) = label {
                actions.push(div().flex_shrink_0().child(label).into_any_element());
            }
            return actions;
        }
        let Some(format) = self
            .tabs
            .document(doc_id)
            .and_then(|doc| doc.path())
            .and_then(RasterFormat::from_path)
        else {
            return Vec::new();
        };
        self.image_actions(format)
            .enumerate()
            .map(|(index, (tool, command))| {
                let tool = tool.clone();
                let command = command.clone();
                Button::new(("image-action", index))
                    .xsmall()
                    .ghost()
                    .label(command.label.clone())
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        ws.begin_image_edit(doc_id, tool.clone(), command.clone(), window, cx);
                    }))
                    .into_any_element()
            })
            .collect()
    }

    pub(super) fn render_image_edit_canvas(
        pane: PaneId,
        doc: DocumentId,
        preview: &EditPreview,
        scale: f32,
        cx: &RenderCx<'_>,
    ) -> AnyElement {
        let fit_bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let (down_bounds, move_bounds, up_bounds, out_bounds) = (
            fit_bounds.clone(),
            fit_bounds.clone(),
            fit_bounds.clone(),
            fit_bounds.clone(),
        );
        div()
            .relative()
            .w(relative(scale))
            .h(relative(scale))
            .cursor(CursorStyle::Crosshair)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |ws, event: &MouseDownEvent, _, cx| {
                    let Some(bounds) = down_bounds.get() else {
                        return;
                    };
                    if let Some(preview) = ws.editable_preview(doc) {
                        preview.begin_canvas_drag(
                            pane,
                            normalized_point(bounds, event.position),
                            [
                                f64::from(px(9.0) / bounds.size.width),
                                f64::from(px(9.0) / bounds.size.height),
                            ],
                        );
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |ws, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && let Some(bounds) = move_bounds.get()
                {
                    ws.update_image_selection(
                        doc,
                        pane,
                        normalized_point(bounds, event.position),
                        false,
                        cx,
                    );
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |ws, event: &MouseUpEvent, _, cx| {
                    if let Some(bounds) = up_bounds.get() {
                        ws.update_image_selection(
                            doc,
                            pane,
                            normalized_point(bounds, event.position),
                            true,
                            cx,
                        );
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |ws, event: &MouseUpEvent, _, cx| {
                    if let Some(bounds) = out_bounds.get() {
                        ws.update_image_selection(
                            doc,
                            pane,
                            normalized_point(bounds, event.position),
                            true,
                            cx,
                        );
                    }
                }),
            )
            .child(
                img(preview.image.source_preview().to_owned())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            )
            .child(selection_overlay(preview, fit_bounds, cx))
            .into_any_element()
    }

    fn editable_preview(&mut self, doc: DocumentId) -> Option<&mut EditPreview> {
        let edit = self.image_viewers.get_mut(&doc)?.edit.as_mut()?;
        if edit.exporting || edit.resize.is_some() {
            return None;
        }
        edit.preview.as_mut()
    }

    fn update_image_selection(
        &mut self,
        doc: DocumentId,
        pane: PaneId,
        position: [f64; 2],
        finished: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(preview) = self.editable_preview(doc) else {
            return;
        };
        if preview.update_canvas_drag(pane, position, finished) {
            cx.notify();
        }
    }
}

fn selection_overlay(
    preview: &EditPreview,
    fit_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    cx: &RenderCx<'_>,
) -> impl IntoElement {
    let selection = preview.crop_selection();
    let marks = preview.visible_annotations();
    let image_size = preview.image.size();
    let accent = cx.theme().primary;
    let handle_color = cx.theme().foreground;
    canvas(
        move |bounds, _, _| {
            let fitted = ObjectFit::Contain.get_bounds(
                bounds,
                size(image_size.width.into(), image_size.height.into()),
            );
            fit_bounds.set(Some(fitted));
            fitted
        },
        move |_, fitted, window, _| {
            if let Some(rect) = selection {
                let bounds = selection_bounds(fitted, rect, image_size);
                paint_crop(bounds, fitted, accent, handle_color, window);
            }
            for mark in marks {
                paint_annotation(mark, fitted, image_size, window);
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

fn paint_crop(
    rect: Bounds<Pixels>,
    image: Bounds<Pixels>,
    accent: gpui_kit::Hsla,
    handle_color: gpui_kit::Hsla,
    window: &mut Window,
) {
    let point = |x, y| Point { x, y };
    let [left, right] = [rect.origin.x, rect.origin.x + rect.size.width];
    let [top, bottom] = [rect.origin.y, rect.origin.y + rect.size.height];
    let [image_left, image_top] = [image.origin.x, image.origin.y];
    let [image_right, image_bottom] =
        [image_left + image.size.width, image_top + image.size.height];
    let shade = rgb(0).opacity(0.48);
    for (a, b) in [
        (point(image_left, image_top), point(image_right, top)),
        (point(image_left, bottom), point(image_right, image_bottom)),
        (point(image_left, top), point(left, bottom)),
        (point(right, top), point(image_right, bottom)),
    ] {
        if a.x < b.x && a.y < b.y {
            window.paint_quad(fill(Bounds::from_corners(a, b), shade));
        }
    }
    window.paint_quad(outline(rect, accent, BorderStyle::default()));

    let [mid_x, mid_y] = [left + rect.size.width / 2.0, top + rect.size.height / 2.0];
    for (x, y) in [
        (left, top),
        (mid_x, top),
        (right, top),
        (left, mid_y),
        (right, mid_y),
        (left, bottom),
        (mid_x, bottom),
        (right, bottom),
    ] {
        let handle = Bounds {
            origin: point(x - px(3.0), y - px(3.0)),
            size: size(px(6.0), px(6.0)),
        };
        window.paint_quad(fill(handle, handle_color));
        window.paint_quad(outline(handle, rgb(0x0016_1616), BorderStyle::default()));
    }
}

fn paint_annotation(
    mark: Annotation,
    bounds: Bounds<Pixels>,
    image: ImageSize,
    window: &mut Window,
) {
    let x_scale = f64::from(bounds.size.width) / f64::from(image.width);
    let y_scale = f64::from(bounds.size.height) / f64::from(image.height);
    let width = annotation_width(image);
    let to_px = |value| px(num_traits::cast(value).unwrap_or_default());
    let points = mark.path(width);
    let Some((first, rest)) = points.split_first() else {
        return;
    };
    let position = |[x, y]: [f64; 2]| bounds.origin + point(to_px(x * x_scale), to_px(y * y_scale));
    let mut path = PathBuilder::stroke(to_px(width * x_scale.min(y_scale)).max(px(0.75)));
    path.move_to(position(*first));
    for &point in rest {
        path.line_to(position(point));
    }
    if let Ok(path) = path.build() {
        let [red, green, blue] = mark.color.rgb();
        let color = u32::from_be_bytes([0, red, green, blue]);
        window.paint_path(path, rgb(color));
    }
}

fn normalized_point(bounds: Bounds<Pixels>, position: Point<Pixels>) -> [f64; 2] {
    [
        f64::from((position.x - bounds.origin.x) / bounds.size.width),
        f64::from((position.y - bounds.origin.y) / bounds.size.height),
    ]
}

fn selection_bounds(
    fitted: Bounds<Pixels>,
    rect: ImageSelection,
    image: ImageSize,
) -> Bounds<Pixels> {
    let fraction = |value, total| {
        num_traits::cast::<_, f32>(f64::from(value) / f64::from(total)).unwrap_or_default()
    };
    Bounds {
        origin: fitted.origin
            + point(
                fitted.size.width * fraction(rect.x, image.width),
                fitted.size.height * fraction(rect.y, image.height),
            ),
        size: size(
            fitted.size.width * fraction(rect.width, image.width),
            fitted.size.height * fraction(rect.height, image.height),
        ),
    }
}
