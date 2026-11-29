//! Buffer-word [`CompletionProvider`] wired into the editor's built-in completion menu.

use std::cell::RefCell;
use std::rc::Rc;

use creso_core::{
    CompletionDismissAction, CompletionDismissState, DocumentId, MAX_BUFFER_COMPLETIONS,
    MIN_AUTO_PREFIX_CHARS, MIN_INVOKED_PREFIX_CHARS, TabManager, identifier_prefix, is_word_char,
    suggest_buffer_words,
};
use gpui_kit::component::input::{CompletionProvider, Rope};
use gpui_kit::{App, Result, Task, Window};
use lsp_types::{CompletionContext, CompletionItem, CompletionResponse, CompletionTriggerKind};

/// Closure that returns additional buffer texts to scan for word suggestions.
type ExtraBuffers = Rc<dyn Fn(&App) -> Vec<String>>;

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
        tabs_source: impl Fn(&App) -> Vec<String> + 'static,
    ) -> Rc<Self> {
        Rc::new(Self {
            tabs: Rc::new(tabs_source),
            dismiss,
        })
    }

    /// Collects text from every open document in `tabs`, optionally skipping one id.
    pub(crate) fn collect_tab_texts(tabs: &TabManager, skip: Option<DocumentId>) -> Vec<String> {
        tabs.documents()
            .iter()
            .filter(|doc| skip.is_none_or(|id| doc.id() != id))
            .filter(|doc| doc.can_edit_text())
            .map(creso_core::Document::text)
            .collect()
    }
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

        let active = text.to_string();
        let prefix = identifier_prefix(&active, offset).to_owned();
        let min_chars = if invoked {
            MIN_INVOKED_PREFIX_CHARS
        } else {
            MIN_AUTO_PREFIX_CHARS
        };
        if prefix.chars().count() < min_chars {
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        }

        let mut sources = vec![active];
        sources.extend((self.tabs)(cx));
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
        Task::ready(Ok(CompletionResponse::Array(items)))
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        !new_text.is_empty() && new_text.chars().all(is_word_char)
    }
}
