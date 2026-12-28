//! The read-only preview that opens when a context chip with a snippet or an image is clicked.
//!
//! Nothing here exists until a chip is clicked: the preview is one dialog with its own entity,
//! and the timeline and the composer are not notified by it. Text rows are laid out through a
//! `uniform_list`, so only the visible lines are shaped, however long the paste is.

use std::sync::Arc;

use creso_agents::{ContextAttachment, LocalSessionId};
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::Button;
use creso_kit::component::input::InlineTokenClickEvent;
use creso_kit::component::{ActiveTheme, Icon, Sizable, WindowExt as _};
use creso_kit::{
    App, AppContext as _, ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, Render, Styled, StyledImage as _, UniformListScrollHandle, Window,
    div, img, px, uniform_list,
};

use super::attachments::{attachment_icon, gpui_image_from_attachment};
use crate::agent_panel::AgentPanelView;
use crate::agent_panel::chip_preview::{ChipPreview, chip_preview, has_preview_content};
use crate::workspace::CresoWorkspace;

/// Height of one text row in the preview, in rems, so rows grow with the window's interface zoom
/// together with the `text_xs` font instead of clipping it.
const ROW_HEIGHT_REMS: f32 = 1.25;

/// Where a clicked chip's content is looked up when the click arrives.
#[derive(Debug, Clone)]
pub(super) enum ChipSource {
    /// Chip `index` of a sent chat message.
    Message { msg_id: u64, index: usize },
    /// Chip `index` of an unsent prompt that is connecting.
    Prompt { id: u64, index: usize },
    /// Inline token of the queued-message editor.
    QueueEdit { token_id: String },
    /// Inline token of the sent-message editor.
    RewindEdit { token_id: String },
}

/// The chip a click on a message points at, by its position in the owner's chip list.
pub(super) fn chip_index(chips: &[ContextAttachment], chip: &ContextAttachment) -> Option<usize> {
    chips
        .iter()
        .position(|candidate| std::ptr::eq(candidate, chip))
}

/// Opens the preview of `chip` in a dialog; chips without content do nothing.
pub(super) fn open_chip_preview(chip: &ContextAttachment, window: &mut Window, cx: &mut App) {
    if !has_preview_content(chip) {
        return;
    }
    let Some(preview) = chip_preview(chip) else {
        return;
    };
    let icon = attachment_icon(chip);
    let view = cx.new(|_| ChipPreviewView {
        preview: Arc::new(preview),
        icon,
        scroll: UniformListScrollHandle::new(),
        copied: false,
    });
    window.open_dialog(cx, move |dialog, window, _| {
        dialog
            .centered()
            .w((window.rem_size() * 44.0).min(window.viewport_size().width * 0.94))
            .title(tr!("agents.chip_preview_dialog.attached_context"))
            .child(view.clone())
    });
}

/// Wires a click on an inline token of the composer's own queue/rewind editors.
pub(super) fn token_click_listener(
    workspace: creso_kit::WeakEntity<CresoWorkspace>,
    local_id: LocalSessionId,
    source: impl Fn(String) -> ChipSource + 'static,
) -> impl Fn(&InlineTokenClickEvent, &mut Window, &mut App) + 'static {
    move |event, window, cx| {
        let token_id = event.token().id().to_string();
        let source = source(token_id);
        let _ = workspace.update(cx, |workspace, cx| {
            open_chip_preview_from(workspace, local_id, &source, window, cx);
        });
    }
}

/// Opens the preview for the chip `source` names in chat `local_id`, if it still exists.
pub(super) fn open_chip_preview_from(
    workspace: &CresoWorkspace,
    local_id: LocalSessionId,
    source: &ChipSource,
    window: &mut Window,
    cx: &mut App,
) {
    let chip = workspace
        .agent_session_ref(local_id, cx)
        .and_then(|session| {
            let state = session.state;
            match source {
                ChipSource::Message { msg_id, index } => state
                    .messages
                    .iter()
                    .find(|msg| msg.id == *msg_id)
                    .and_then(|msg| msg.context_chips.get(*index)),
                ChipSource::Prompt { id, index } => state
                    .prompt_queue
                    .iter()
                    .find(|prompt| prompt.id == *id)
                    .and_then(|prompt| prompt.attachments.get(*index)),
                ChipSource::QueueEdit { token_id } => session
                    .ui
                    .queue_edit
                    .as_ref()
                    .and_then(|edit| edit.inline_attachments.get(token_id)),
                ChipSource::RewindEdit { token_id } => session
                    .ui
                    .rewind_edit
                    .as_ref()
                    .and_then(|edit| edit.inline_attachments.get(token_id)),
            }
            .cloned()
        });
    if let Some(chip) = chip {
        open_chip_preview(&chip, window, cx);
    }
}

/// Click on an inline token of the composer.
pub(super) fn composer_token_click(
    cx: &Context<'_, AgentPanelView>,
) -> impl Fn(&InlineTokenClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(|this, event: &InlineTokenClickEvent, window, cx| {
        let id: &str = event.token().id().as_ref();
        if let Some(chip) = this.state.inline_attachments.get(id) {
            open_chip_preview(chip, window, cx);
        }
    })
}

struct ChipPreviewView {
    preview: Arc<ChipPreview>,
    icon: LucideIcon,
    scroll: UniformListScrollHandle,
    copied: bool,
}

impl ChipPreviewView {
    fn header(&self, cx: &App) -> impl IntoElement {
        let theme = cx.theme();
        let preview = &self.preview;
        let details = [
            Some(preview.source.as_str()),
            preview.line_summary.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(Icon::new(self.icon).small().flex_shrink_0())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(0.0))
                    .flex_1()
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("@{}", preview.label)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(details),
                    ),
            )
    }

    fn copy_button(&self, cx: &Context<'_, Self>) -> Option<Button> {
        let text = self.preview.full_text.clone()?;
        let copied = self.copied;
        Some(
            Button::new("chip-preview-copy")
                .xsmall()
                .outline()
                .icon(
                    Icon::new(if copied {
                        LucideIcon::Check
                    } else {
                        LucideIcon::Copy
                    })
                    .xsmall(),
                )
                .label(if copied {
                    tr!("agents.shared.copied")
                } else {
                    tr!("common.copy")
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
                    if !this.copied {
                        this.copied = true;
                        cx.notify();
                    }
                })),
        )
    }

    fn body(&self, window: &Window, cx: &Context<'_, Self>) -> creso_kit::AnyElement {
        let theme = cx.theme();
        let max_height = window.viewport_size().height * 0.55;
        if let Some(image) = self
            .preview
            .image
            .as_ref()
            .and_then(gpui_image_from_attachment)
        {
            return div()
                .flex()
                .justify_center()
                .max_h(max_height)
                .rounded_md()
                .bg(theme.secondary)
                .p_2()
                .child(img(image).max_h(max_height).object_fit(ObjectFit::Contain))
                .into_any_element();
        }
        let preview = self.preview.clone();
        let rows = preview.lines.len();
        let row_height = window.rem_size() * ROW_HEIGHT_REMS;
        // `py_2` adds half a rem above and below the rows.
        let height = max_height.min(
            row_height * f32::from(u16::try_from(rows).unwrap_or(u16::MAX)) + window.rem_size(),
        );
        let fg = theme.foreground;
        let mut body = div().flex().flex_col().gap_1();
        if let Some(note) = preview.cut_note.clone() {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(note),
            );
        }
        body.child(
            div()
                .h(height)
                .rounded_md()
                .bg(theme.secondary)
                .py_2()
                .px_2()
                .font_family(theme.mono_font_family.clone())
                .text_xs()
                .line_height(row_height)
                .text_color(fg)
                .child(
                    uniform_list(
                        "chip-preview-lines",
                        rows,
                        cx.processor(move |_, range: std::ops::Range<usize>, _, _| {
                            range
                                .filter_map(|index| preview.lines.get(index).map(|l| (index, l)))
                                .map(|(index, line)| {
                                    div()
                                        .id(("chip-preview-line", index))
                                        .h(row_height)
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .child(line.clone())
                                })
                                .collect()
                        }),
                    )
                    .size_full()
                    .track_scroll(&self.scroll),
                ),
        )
        .into_any_element()
    }
}

impl Render for ChipPreviewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let copy = self.copy_button(cx);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w(px(0.0)).child(self.header(cx)))
                    .children(copy),
            )
            .child(self.body(window, cx))
    }
}
