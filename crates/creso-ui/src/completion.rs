//! Buffer-word [`CompletionProvider`] wired into the editor's built-in completion menu.

use std::cell::RefCell;
use std::rc::Rc;

use creso_core::{
    CompletionDismissAction, CompletionDismissState, DocumentId, DocumentTextSnapshot,
    MAX_BUFFER_COMPLETIONS, MAX_COMPLETION_ACTIVE_BYTES, MAX_COMPLETION_TAB_BYTES,
    MIN_AUTO_PREFIX_CHARS, MIN_INVOKED_PREFIX_CHARS, TabManager, identifier_prefix, is_word_char,
    suggest_buffer_words,
};
use gpui_kit::component::input::{CompletionProvider, Rope, RopeExt as _};
use gpui_kit::{App, Result, Task, Window};
use lsp_types::{CompletionContext, CompletionItem, CompletionResponse, CompletionTriggerKind};

/// Closure that returns O(1) structurally shared rope snapshots for additional open buffers.
type ExtraBuffers = Rc<dyn Fn(&App) -> Vec<DocumentTextSnapshot>>;

/// Shared Escape/click-out guard so the menu does not reopen at the same caret.
pub(crate) type CompletionDismissGuard = Rc<RefCell<CompletionDismissState>>;

/// Suggests identifiers already present in open buffers via the editor completion popover.
pub(crate) struct BufferWordProvider {
    /// Open documents consulted in addition to the active editor rope.
    tabs: ExtraBuffers,
    /// Suppresses auto-trigger after dismiss until the caret moves.
    dismiss: CompletionDismissGuard,
}

impl std::fmt::Debug for BufferWordProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BufferWordProvider").finish_non_exhaustive()
    }
}

impl BufferWordProvider {
    /// Builds a provider that also scans every document in `tabs_source`.
    pub(crate) fn with_open_tabs(
        dismiss: CompletionDismissGuard,
        tabs_source: impl Fn(&App) -> Vec<DocumentTextSnapshot> + 'static,
    ) -> Rc<Self> {
        Rc::new(Self {
            tabs: Rc::new(tabs_source),
            dismiss,
        })
    }

    /// Collects cheap O(1) rope snapshots from every open text document in `tabs`, optionally
    /// skipping one id.
    pub(crate) fn collect_tab_snapshots(
        tabs: &TabManager,
        skip: Option<DocumentId>,
    ) -> Vec<DocumentTextSnapshot> {
        tabs.documents()
            .iter()
            .filter(|doc| skip.is_none_or(|id| doc.id() != id))
            .filter(|doc| doc.can_edit_text() && doc.text_byte_len() <= MAX_COMPLETION_TAB_BYTES)
            .map(creso_core::Document::text_snapshot)
            .collect()
    }
}

/// Extracts only the active line up to `offset` so prefix detection stays O(line length) instead
/// of materializing the whole file on every keystroke.
fn identifier_prefix_in_rope(text: &Rope, offset: usize) -> String {
    let clamped = offset.min(text.len());
    let row = text.offset_to_point(clamped).row;
    let line_start = text.line_start_offset(row).min(clamped);
    let line_prefix = text.slice(line_start..clamped).to_string();
    identifier_prefix(&line_prefix, line_prefix.len()).to_owned()
}

/// Feeds menu visibility into `dismiss` and reports whether the popover must be closed again.
pub(crate) fn note_completion_menu(
    dismiss: &CompletionDismissGuard,
    open: bool,
    cursor: usize,
    text_len: usize,
) -> CompletionDismissAction {
    dismiss.borrow_mut().note(open, cursor, text_len)
}

impl CompletionProvider for BufferWordProvider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        trigger: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let invoked = trigger.trigger_kind == CompletionTriggerKind::INVOKED;
        if invoked {
            self.dismiss.borrow_mut().clear();
        } else if self.dismiss.borrow().suppresses_auto_at(offset) {
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        }
        if text.len() > MAX_COMPLETION_ACTIVE_BYTES {
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        }

        let prefix = identifier_prefix_in_rope(text, offset);
        let min_chars = if invoked {
            MIN_INVOKED_PREFIX_CHARS
        } else {
            MIN_AUTO_PREFIX_CHARS
        };
        if prefix.chars().count() < min_chars {
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        }

        // Capture O(1) structurally shared rope clones on the UI thread, then materialize strings
        // and scan identifiers on the background executor so rapid typing never stalls frames.
        let active_rope = text.clone();
        let tab_snapshots = (self.tabs)(cx);
        cx.background_executor().spawn(async move {
            let mut sources = Vec::with_capacity(1 + tab_snapshots.len());
            sources.push(active_rope.to_string());
            sources.extend(
                tab_snapshots
                    .into_iter()
                    .map(DocumentTextSnapshot::into_string),
            );
            let source_refs: Vec<&str> = sources.iter().map(String::as_str).collect();
            let labels = suggest_buffer_words(&source_refs, &prefix, MAX_BUFFER_COMPLETIONS);
            let items = labels
                .into_iter()
                .map(|label| CompletionItem {
                    label,
                    kind: Some(lsp_types::CompletionItemKind::TEXT),
                    ..Default::default()
                })
                .collect();
            Ok(CompletionResponse::Array(items))
        })
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        !new_text.is_empty() && new_text.chars().all(is_word_char)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::input::Rope;

    use super::identifier_prefix_in_rope;

    #[test]
    fn extracts_identifier_prefix_from_single_line_without_scanning_whole_buffer() {
        let rope = Rope::from("alpha_one\n    let foo_bar = 1;\nomega");
        let offset = "alpha_one\n    let foo_b".len();
        assert_eq!(identifier_prefix_in_rope(&rope, offset), "foo_b");
        assert_eq!(identifier_prefix_in_rope(&rope, "alpha_one\n".len()), "");
        assert_eq!(identifier_prefix_in_rope(&rope, rope.len() + 99), "omega");
    }
}
