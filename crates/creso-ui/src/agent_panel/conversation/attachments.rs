use std::sync::Arc;

use creso_agents::{AttachedImage, ContextAttachment};
use gpui_kit::{
    Div, Image, ImageFormat, ObjectFit, ParentElement, Styled, StyledImage, div, img, px,
};

pub(super) fn render_attachment_chip(
    chip: &ContextAttachment,
    bg: gpui_kit::Hsla,
    fg: gpui_kit::Hsla,
    removable: bool,
) -> Div {
    let label = if removable {
        format!("@{} ×", chip.label)
    } else {
        format!("@{}", chip.label)
    };

    if let Some(image) = chip.image.as_ref().and_then(gpui_image_from_attachment) {
        let thumb_size = if removable { px(56.0) } else { px(96.0) };
        return div()
            .flex()
            .flex_col()
            .gap_0p5()
            .rounded_md()
            .bg(bg)
            .p_1()
            .child(
                div()
                    .size(thumb_size)
                    .rounded_sm()
                    .overflow_hidden()
                    .bg(gpui_kit::black().opacity(0.25))
                    .child(
                        img(image)
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .rounded_sm(),
                    ),
            )
            .child(div().px_0p5().text_xs().text_color(fg).child(label));
    }

    div()
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .bg(bg)
        .text_xs()
        .text_color(fg)
        .child(label)
}

fn gpui_image_from_attachment(image: &AttachedImage) -> Option<Arc<Image>> {
    let bytes = image.bytes();
    if bytes.is_empty() {
        return None;
    }
    let format = ImageFormat::from_mime_type(&image.mime_type)?;
    Some(Arc::new(Image::from_bytes(format, bytes.to_vec())))
}
