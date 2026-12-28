//! Buffer-word [`CompletionProvider`] wired into the editor's built-in completion menu.

mod symbols;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use creso_core::snippets::{Snippet, match_snippets};
use creso_core::{
    CompletionDismissAction, CompletionDismissState, DocumentId, DocumentTextSnapshot, LanguageId,
    MAX_BUFFER_COMPLETIONS, MAX_COMPLETION_ACTIVE_BYTES, MAX_COMPLETION_TAB_BYTES,
    MIN_AUTO_PREFIX_CHARS, MIN_INVOKED_PREFIX_CHARS, TabManager, identifier_prefix, is_word_char,
    suggest_buffer_words,
};
use creso_kit::component::input::{CompletionProvider, Rope, RopeExt as _};
use creso_kit::{App, Result, Task, WeakEntity, Window};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse,
    CompletionTriggerKind, InsertTextFormat,
};

use crate::language_tools::{
    self,
    completion::{AssistIndex, COMPLETION_BUDGET},
};
use crate::snippets::{SnippetLibraryHandle, fetch_snippets, snippet_query};
use crate::workspace::CresoWorkspace;
use symbols::{SymbolLookup, word_and_symbol_items};

/// Shared Escape/click-out guard so the menu does not reopen at the same caret.
pub(crate) type CompletionDismissGuard = Rc<RefCell<CompletionDismissState>>;

/// Most snippet suggestions shown for one query (before the buffer words).
const MAX_SNIPPET_COMPLETIONS: usize = 20;

/// Suggests snippets, identifiers already present in open buffers, and project symbols via the
/// editor completion popover.
pub(crate) struct BufferWordProvider {
    /// Workspace that owns the open documents consulted in addition to the active editor rope.
    workspace: WeakEntity<CresoWorkspace>,
    /// Document this editor shows (skipped among the open tabs).
    doc_id: DocumentId,
    /// Lazily loaded snippets offered before the buffer words.
    snippets: SnippetLibraryHandle,
    /// Suppresses auto-trigger after dismiss until the caret moves.
    dismiss: CompletionDismissGuard,
    /// Completion tools from extensions; read instead of the workspace, which may be updating.
    assist: AssistIndex,
}

impl std::fmt::Debug for BufferWordProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BufferWordProvider").finish_non_exhaustive()
    }
}

impl BufferWordProvider {
    /// Builds the provider for the editor of `doc_id`.
    pub(crate) fn for_document(
        dismiss: CompletionDismissGuard,
        doc_id: DocumentId,
        workspace: WeakEntity<CresoWorkspace>,
        snippets: SnippetLibraryHandle,
        assist: AssistIndex,
    ) -> Rc<Self> {
        Rc::new(Self {
            workspace,
            doc_id,
            snippets,
            dismiss,
            assist,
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

    /// Snippets, buffer words and project symbols for `prefix`, scanned off the UI thread.
    fn builtin_items(&self, text: &Rope, prefix: String, cx: &App) -> Task<Vec<CompletionItem>> {
        // Capture O(1) structurally shared rope clones on the UI thread, then materialize strings
        // and scan identifiers on the background executor so rapid typing never stalls frames.
        let active_rope = text.clone();
        let (tab_snapshots, snippet_query, symbol_lookup) =
            self.workspace
                .upgrade()
                .map_or_else(Default::default, |workspace| {
                    let workspace = workspace.read(cx);
                    (
                        Self::collect_tab_snapshots(&workspace.tabs, Some(self.doc_id)),
                        snippet_query(workspace, self.doc_id),
                        SymbolLookup::for_document(workspace, self.doc_id),
                    )
                });
        let snippets = snippet_query.map(|query| {
            let fetch = fetch_snippets(&self.snippets, query.project_root, cx);
            (query.language, fetch)
        });
        cx.background_executor().spawn(async move {
            let mut items = match snippets {
                Some((language, fetch)) => {
                    snippet_items(&fetch.snippets().await, language, &prefix)
                }
                None => Vec::new(),
            };
            let mut sources = Vec::with_capacity(1 + tab_snapshots.len());
            sources.push(active_rope.to_string());
            sources.extend(
                tab_snapshots
                    .into_iter()
                    .map(DocumentTextSnapshot::into_string),
            );
            let source_refs: Vec<&str> = sources.iter().map(String::as_str).collect();
            let labels = suggest_buffer_words(&source_refs, &prefix, MAX_BUFFER_COMPLETIONS);
            let symbols =
                symbol_lookup.map_or_else(Default::default, |lookup| lookup.find(&labels, &prefix));
            items.extend(word_and_symbol_items(labels, symbols));
            items
        })
    }
}

/// The character just typed when it (not a word) opened the request.
fn typed_trigger(text: &Rope, offset: usize, trigger: &CompletionContext) -> Option<String> {
    if trigger.trigger_kind != CompletionTriggerKind::TRIGGER_CHARACTER || offset == 0 {
        return None;
    }
    let ch = text.chars_at(offset.min(text.len())).reversed().next()?;
    (!is_word_char(ch)).then(|| ch.to_string())
}

/// Completion items for the snippets of `language` matching `prefix`.
fn snippet_items(snippets: &[Snippet], language: LanguageId, prefix: &str) -> Vec<CompletionItem> {
    match_snippets(snippets, language, prefix, MAX_SNIPPET_COMPLETIONS)
        .into_iter()
        .map(|matched| {
            let summary = matched
                .snippet
                .description
                .as_deref()
                .unwrap_or(&matched.snippet.name);
            CompletionItem {
                label: matched.prefix.to_owned(),
                kind: Some(CompletionItemKind::SNIPPET),
                detail: Some(tr!("app.completion.snippet", summary)),
                insert_text: Some(matched.snippet.body.clone()),
                insert_text_format: Some(InsertTextFormat::SNIPPET),
                ..Default::default()
            }
        })
        .collect()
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
        let builtin = prefix.chars().count() >= min_chars;
        let typed = typed_trigger(text, offset, &trigger);
        let extension =
            language_tools::completion::prepare(&self.assist, self.doc_id, text, offset, typed);
        let builtin_items = builtin.then(|| self.builtin_items(text, prefix, cx));
        let Some(prepared) = extension else {
            return builtin_items.map_or_else(
                || Task::ready(Ok(CompletionResponse::Array(Vec::new()))),
                |task| {
                    cx.background_executor()
                        .spawn(async move { Ok(CompletionResponse::Array(task.await)) })
                },
            );
        };
        let workspace = self.workspace.clone();
        let doc_id = self.doc_id;
        cx.spawn(async move |cx| {
            let started = Instant::now();
            // Sent once the editor's update ends: the workspace flushes the waiting edits first.
            let pending = workspace
                .update(cx, |ws, cx| prepared.send(ws, doc_id, cx))
                .ok();
            let items = match builtin_items {
                Some(task) => task.await,
                None => Vec::new(),
            };
            let extension_items = match pending {
                Some(pending) => {
                    let left = COMPLETION_BUDGET.saturating_sub(started.elapsed());
                    let timer = cx.background_executor().timer(left);
                    pending
                        .collect(async move {
                            timer.await;
                        })
                        .await
                }
                None => Vec::new(),
            };
            Ok(CompletionResponse::Array(
                language_tools::completion::merge(items, extension_items),
            ))
        })
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        if new_text.is_empty() {
            return false;
        }
        new_text.chars().all(is_word_char)
            || language_tools::completion::is_trigger(&self.assist, self.doc_id, new_text)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use creso_core::LanguageId;
    use creso_core::snippets::{Snippet, SnippetScope, SnippetSource};
    use creso_kit::component::input::Rope;
    use lsp_types::{CompletionItemKind, InsertTextFormat};

    use super::{identifier_prefix_in_rope, snippet_items};

    #[test]
    fn snippet_items_carry_body_and_description() {
        let snippet = |name: &str, description: Option<&str>| Snippet {
            name: name.into(),
            prefixes: vec!["fn".into()],
            body: "fn $1($2)".into(),
            description: description.map(Into::into),
            scope: SnippetScope::Languages(vec![LanguageId::Rust]),
            source: SnippetSource::User,
            path: PathBuf::from("rust.json"),
        };
        let snippets = [
            snippet("Function", Some("Plain function")),
            snippet("Bare", None),
        ];
        let items = snippet_items(&snippets, LanguageId::Rust, "f");
        let details: Vec<_> = items
            .iter()
            .filter_map(|item| item.detail.as_deref())
            .collect();
        assert_eq!(details, ["Snippet · Bare", "Snippet · Plain function"]);
        let first = items.first();
        assert_eq!(first.map(|item| item.label.as_str()), Some("fn"));
        assert_eq!(
            first.and_then(|item| item.kind),
            Some(CompletionItemKind::SNIPPET)
        );
        assert_eq!(
            first.and_then(|item| item.insert_text_format),
            Some(InsertTextFormat::SNIPPET)
        );
        assert_eq!(
            first.and_then(|item| item.insert_text.as_deref()),
            Some("fn $1($2)")
        );
        assert_eq!(snippet_items(&snippets, LanguageId::Python, "f").len(), 0);
    }

    #[test]
    fn extracts_identifier_prefix_from_single_line_without_scanning_whole_buffer() {
        let rope = Rope::from("alpha_one\n    let foo_bar = 1;\nomega");
        let offset = "alpha_one\n    let foo_b".len();
        assert_eq!(identifier_prefix_in_rope(&rope, offset), "foo_b");
        assert_eq!(identifier_prefix_in_rope(&rope, "alpha_one\n".len()), "");
        assert_eq!(identifier_prefix_in_rope(&rope, rope.len() + 99), "omega");
    }
}
