//! Color tools: extensions that report color literals (`colors = true`), drawn as swatches by
//! [`crate::color_preview`] and edited with its color picker.
//!
//! A color tool follows an editor only while Settings → Editor → Color picker allows the file's
//! type. The Color Picker reports no colors for files larger than
//! [`creso_core::MAX_COLOR_PREVIEW_BYTES`]; files over the full-text limit are not followed. Edits move the
//! colors along with the text; the workspace redraws only when a report changes them.

use creso_core::DocumentId;
use creso_extension_api::language::{ColorDecoration, FormatColorParams};

use super::WorkspaceCx;
use super::worker::Command;
use crate::workspace::{CresoWorkspace, EditorSlot};

/// The colors of the editor of `slot`, when a color tool follows it.
pub(crate) fn colors_of(slot: &EditorSlot) -> Option<&[ColorDecoration]> {
    slot.color_tools.as_ref().map(|tools| tools.colors.items())
}

/// The color whose literal contains `offset` in the editor of `slot`.
pub(crate) fn color_at(slot: &EditorSlot, offset: usize) -> Option<&ColorDecoration> {
    slot.color_tools.as_ref()?.colors.at(offset)
}

/// Identifies the color tool attachment of an editor, so an answer that arrives after the tool
/// changed is dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ColorToolRef(u64);

/// The current color tool attachment of `slot`.
pub(crate) fn tool_ref(slot: &EditorSlot) -> Option<ColorToolRef> {
    slot.color_tools
        .as_ref()
        .map(|tools| ColorToolRef(tools.document))
}

/// The answer to a picked color: the literal's replacement, `None` when the tool does not
/// recognize the literal, or why it failed.
pub(crate) type ColorReply = async_channel::Receiver<Result<Option<String>, String>>;

/// Asks the color tool of `doc_id` to write `rgba` in the notation of `literal`. `None` when no
/// color tool follows the editor.
pub(crate) fn format_color(
    ws: &CresoWorkspace,
    doc_id: DocumentId,
    literal: String,
    rgba: [u8; 4],
) -> Option<(ColorToolRef, ColorReply)> {
    let tools = ws.editors.get(&doc_id)?.color_tools.as_ref()?;
    let (reply, receiver) = async_channel::bounded(1);
    tools.send(Command::FormatColor {
        document: tools.document,
        revision: tools.diagnostics.revision(),
        params: FormatColorParams {
            tool: tools.tool.clone(),
            literal,
            rgba,
        },
        reply,
    });
    Some((ColorToolRef(tools.document), receiver))
}

/// The color allowlist changed: stop the color tools of files it no longer allows and start
/// them for files it now allows.
pub(crate) fn refresh(ws: &mut CresoWorkspace, cx: &mut WorkspaceCx<'_>) {
    if !ws.extensions.language_tools.is_active() {
        return;
    }
    let ids: Vec<DocumentId> = ws.editors.keys().copied().collect();
    let mut changed = false;
    for doc_id in ids {
        let allowed = ws
            .tabs
            .document(doc_id)
            .is_some_and(|doc| ws.config.color_picker_enabled_for_path(doc.path()));
        let Some(slot) = ws.editors.get_mut(&doc_id) else {
            continue;
        };
        match (allowed, slot.color_tools.is_some()) {
            (false, true) => {
                super::attachments::detach_where(slot, super::EditorTools::is_color_tool, cx);
                changed = true;
            }
            (true, false) => super::attach_tool(ws, doc_id, true, cx),
            _ => {}
        }
    }
    if changed {
        cx.notify();
    }
}
