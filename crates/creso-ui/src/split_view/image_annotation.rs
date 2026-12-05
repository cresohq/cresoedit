use crate::workspace::render_cx::RenderCx;
use creso_core::DocumentId;
use creso_extensions::image_api::{AnnotationColor, AnnotationShape};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Selectable, Sizable};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, div, px, rgb};

use crate::workspace::CresoWorkspace;

impl CresoWorkspace {
    pub(super) fn render_image_annotation_controls(
        &self,
        id: DocumentId,
        at_bottom: bool,
        cx: &RenderCx<'_>,
    ) -> Option<AnyElement> {
        let edit = self.image_viewers.get(&id)?.edit.as_ref()?;
        let marks = edit.preview.as_ref()?.annotations()?;
        let theme = cx.theme();
        let shapes = [
            (AnnotationShape::Arrow, "Arrow"),
            (AnnotationShape::Rectangle, "Rectangle"),
            (AnnotationShape::Circle, "Circle"),
        ];
        let colors = [
            (AnnotationColor::Red, "Red"),
            (AnnotationColor::Yellow, "Yellow"),
            (AnnotationColor::Blue, "Blue"),
            (AnnotationColor::White, "White"),
            (AnnotationColor::Black, "Black"),
        ];
        let panel = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .border_color(theme.border)
            .bg(theme.secondary)
            .children(shapes.map(|(shape, label)| {
                Button::new(label)
                    .xsmall()
                    .ghost()
                    .label(label)
                    .selected(shape == marks.shape)
                    .disabled(edit.exporting)
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        ws.update_image_annotations(
                            id,
                            |preview| {
                                if let Some(marks) = preview.annotations_mut() {
                                    marks.shape = shape;
                                }
                            },
                            cx,
                        );
                    }))
            }))
            .children(colors.map(|(color, label)| {
                let [r, g, b] = color.rgb();
                Button::new(label)
                    .xsmall()
                    .ghost()
                    .tooltip(label)
                    .selected(color == marks.color)
                    .disabled(edit.exporting)
                    .child(
                        div()
                            .size(px(12.0))
                            .rounded_full()
                            .border_1()
                            .border_color(theme.border)
                            .bg(rgb(u32::from_be_bytes([0, r, g, b]))),
                    )
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        ws.update_image_annotations(
                            id,
                            |preview| {
                                if let Some(marks) = preview.annotations_mut() {
                                    marks.color = color;
                                }
                            },
                            cx,
                        );
                    }))
            }))
            .child(
                Button::new(("annotation-undo", id.raw()))
                    .xsmall()
                    .ghost()
                    .label("Undo")
                    .disabled(edit.exporting || marks.marks.is_empty())
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        ws.update_image_annotations(
                            id,
                            |preview| {
                                if let Some(marks) = preview.annotations_mut() {
                                    marks.marks.pop();
                                }
                            },
                            cx,
                        );
                    })),
            );
        Some(
            if at_bottom {
                panel.border_t_1()
            } else {
                panel.border_b_1()
            }
            .into_any_element(),
        )
    }

    fn update_image_annotations(
        &mut self,
        id: DocumentId,
        update: impl FnOnce(&mut crate::workspace::EditPreview),
        cx: &mut Context<'_, Self>,
    ) {
        let Some(edit) = self
            .image_viewers
            .get_mut(&id)
            .and_then(|viewer| viewer.edit.as_mut())
        else {
            return;
        };
        if !edit.exporting
            && let Some(preview) = edit.preview.as_mut()
        {
            update(preview);
            cx.notify();
        }
    }
}
