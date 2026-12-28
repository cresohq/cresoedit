use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use creso_agents::{AttachedImage, ContextAttachment};
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{
    Icon, Sizable,
    input::{InlineTokenContext, InputToken},
};
use creso_kit::{
    Div, Image, ImageFormat, ObjectFit, ParentElement, Styled, StyledImage, div, img, px,
};

pub(super) fn attachment_icon(chip: &ContextAttachment) -> LucideIcon {
    if chip.prompt_skill {
        LucideIcon::WandSparkles
    } else if chip.path.starts_with("clipboard") {
        LucideIcon::ClipboardPaste
    } else if chip.path == Path::new("terminal") {
        LucideIcon::Terminal
    } else if chip.line_range.is_some() {
        LucideIcon::FileCode
    } else {
        LucideIcon::FileText
    }
}

pub(super) fn inline_token_icons(
    attachments: &HashMap<String, ContextAttachment>,
) -> HashMap<String, LucideIcon> {
    attachments
        .iter()
        .map(|(id, chip)| (id.clone(), attachment_icon(chip)))
        .collect()
}

pub(super) fn render_inline_token(
    token: &InlineTokenContext,
    icons: &HashMap<String, LucideIcon>,
) -> InputToken {
    let icon = icons
        .get(token.token().id().as_ref())
        .copied()
        .unwrap_or(LucideIcon::FileText);
    InputToken::new(token).icon(Icon::new(icon).xsmall())
}

pub(super) fn render_attachment_chip(
    chip: &ContextAttachment,
    bg: creso_kit::Hsla,
    fg: creso_kit::Hsla,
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
                    .bg(creso_kit::black().opacity(0.25))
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
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .bg(bg)
        .text_xs()
        .text_color(fg)
        .child(Icon::new(attachment_icon(chip)).xsmall().flex_shrink_0())
        .child(label)
}

pub(super) fn gpui_image_from_attachment(image: &AttachedImage) -> Option<Arc<Image>> {
    let bytes = image.bytes();
    if bytes.is_empty() {
        return None;
    }
    let format = ImageFormat::from_mime_type(&image.mime_type)?;
    Some(Arc::new(Image::from_bytes(format, bytes.to_vec())))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn chip(path: &str, prompt_skill: bool) -> ContextAttachment {
        ContextAttachment {
            label: String::from("review (3 lines)"),
            path: PathBuf::from(path),
            line_range: None,
            snippet: Some(String::from("text")),
            image: None,
            prompt_skill,
            inline_range: None,
        }
    }

    #[test]
    fn skills_get_their_own_icon_instead_of_a_file_or_paste_icon() {
        assert_eq!(attachment_icon(&chip("", true)), LucideIcon::WandSparkles);
        assert_eq!(attachment_icon(&chip("", false)), LucideIcon::FileText);
        assert_eq!(
            attachment_icon(&chip("clipboard", false)),
            LucideIcon::ClipboardPaste
        );
    }
}
