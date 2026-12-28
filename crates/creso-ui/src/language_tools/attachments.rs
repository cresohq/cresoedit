//! The language tools that follow one editor: at most one problem tool and one color tool.

use creso_kit::App;

use super::EditorTools;
use crate::workspace::EditorSlot;

/// Every tool that follows the editor of `slot`.
pub(super) fn all_mut(slot: &mut EditorSlot) -> impl Iterator<Item = &mut EditorTools> {
    slot.language.iter_mut().chain(slot.color_tools.iter_mut())
}

/// The tool that follows the editor of `slot` as `document`.
pub(super) fn find_mut(slot: &mut EditorSlot, document: u64) -> Option<&mut EditorTools> {
    all_mut(slot).find(|tools| tools.document == document)
}

/// Stops the tools of `slot` for which `stop` holds; their file closes in the extension.
pub(super) fn detach_where(
    slot: &mut EditorSlot,
    stop: impl Fn(&EditorTools) -> bool,
    cx: &mut App,
) {
    for attached in [&mut slot.language, &mut slot.color_tools] {
        if attached.as_ref().is_some_and(&stop)
            && let Some(tools) = attached.take()
        {
            tools.clear(&slot.state, cx);
        }
    }
}
