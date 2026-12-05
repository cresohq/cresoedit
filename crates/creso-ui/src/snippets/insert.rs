//! Expands an accepted snippet completion and starts its placeholder session.

use std::rc::Rc;

use creso_core::snippets::{ExpandOptions, SnippetSession, expand_body, indent_unit};
use gpui_kit::base::input::{CompletionInsertHandler, CompletionInsertion};
use gpui_kit::component::input::{EditorState, RopeExt as _};
use lsp_types::{CompletionItem, InsertTextFormat};

use super::SnippetSessionHandle;

/// Editor hook: expands snippet items (body in `insert_text`) with the line's
/// indentation and the editor's indent settings, and stores the new session.
/// Other items keep the default insertion.
pub(crate) fn insert_handler(session: SnippetSessionHandle) -> CompletionInsertHandler {
    Rc::new(move |item, range, editor| {
        let body = snippet_body(item)?;
        let indent = current_line_indent(editor, range.start);
        let tab = editor.indent_tab_size();
        let expanded = expand_body(
            body,
            ExpandOptions {
                base_indent: &indent,
                indent: indent_unit(tab.tab_size, tab.hard_tabs),
            },
        );
        let start = SnippetSession::start(range, &expanded);
        session.borrow_mut().start(start.session);
        Some(CompletionInsertion {
            text: expanded.text,
            selections: start.selections,
        })
    })
}

fn snippet_body(item: &CompletionItem) -> Option<&str> {
    if item.insert_text_format == Some(InsertTextFormat::SNIPPET) {
        item.insert_text.as_deref()
    } else {
        None
    }
}

/// Leading whitespace of the line containing `offset` (only reads that prefix).
fn current_line_indent(editor: &EditorState, offset: usize) -> String {
    let text = editor.text();
    let offset = offset.min(text.len());
    let row = text.offset_to_point(offset).row;
    let line_start = text.line_start_offset(row).min(offset);
    text.slice(line_start..offset)
        .chars()
        .take_while(|ch| *ch == ' ' || *ch == '\t')
        .collect()
}
