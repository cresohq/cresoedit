use std::cell::Cell;
use std::rc::Rc;

use creso_core::{DocumentId, PaneId};
use creso_extensions::image_api::{ImageSelection, ImageSize, RasterFormat};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::{
    AnyElement, BorderStyle, Bounds, Context, CursorStyle, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement, Pixels,
    Point, Styled, StyledImage, canvas, div, fill, img, outline, point, relative, size,
};

use crate::workspace::{CresoWorkspace, EditPreview, image_selection_between};

impl CresoWorkspace {
    pub(super) fn render_image_actions(
        &self,
        doc_id: DocumentId,
        cx: &Context<'_, Self>,
    ) -> Vec<AnyElement> {
        if let Some(edit) = self
            .image_viewers
            .get(&doc_id)
            .and_then(|viewer| viewer.edit.as_ref())
        {
            let selection = edit.preview.as_ref().and_then(|preview| preview.selection);
            let label = if edit.exporting {
                Some("Saving…".into())
            } else if let Some(rect) = selection {
                Some(format!("{}×{} px", rect.width, rect.height))
            } else if edit.preview.is_none() {
                Some("Preparing image…".into())
            } else {
                edit.resize.is_none().then(|| "Drag to select".into())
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

    pub(super) fn render_image_selection(
        pane: PaneId,
        doc: DocumentId,
        preview: &EditPreview,
        scale: f32,
        cx: &Context<'_, Self>,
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
                    let Some(bounds) = down_bounds
                        .get()
                        .filter(|bounds| bounds.contains(&event.position))
                    else {
                        return;
                    };
                    if let Some(preview) = ws.editable_preview(doc) {
                        preview.anchor = Some((pane, normalized_point(bounds, event.position)));
                        preview.selection = None;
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
                img(preview.image.preview().to_owned())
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
        let Some((origin_pane, start)) = preview.anchor else {
            return;
        };
        if origin_pane != pane {
            return;
        }
        let selection = image_selection_between(start, position, preview.image.size());
        if finished {
            preview.anchor = None;
        }
        if preview.selection != selection {
            preview.selection = selection;
            cx.notify();
        }
    }
}

fn selection_overlay(
    preview: &EditPreview,
    fit_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement {
    let selection = preview.selection;
    let preview_size = preview.image.preview_size();
    let image_size = preview.image.size();
    let accent = cx.theme().primary;
    let mask = accent.opacity(0.20);
    canvas(
        move |bounds, _, _| {
            let fitted = ObjectFit::Contain.get_bounds(
                bounds,
                size(preview_size.width.into(), preview_size.height.into()),
            );
            fit_bounds.set(Some(fitted));
            fitted
        },
        move |_, fitted, window, _| {
            if let Some(rect) = selection {
                let bounds = selection_bounds(fitted, rect, image_size);
                window.paint_quad(fill(bounds, mask));
                window.paint_quad(outline(bounds, accent, BorderStyle::default()));
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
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
