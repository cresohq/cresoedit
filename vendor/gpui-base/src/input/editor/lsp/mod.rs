use anyhow::Result;
use gpui::{App, Context, Task, Window};
use std::rc::Rc;

use crate::input::{EditorMode, InputBaseState, RopeExt};

mod code_actions;
mod completions;
mod definitions;
mod hover;
mod overlay;
mod pointer_modifiers;

pub use code_actions::*;
pub use completions::*;
pub use definitions::*;
pub use hover::*;
pub use overlay::*;
// CresoEdit patch: public so the host can resolve modifiers for URL hover/click.
pub use pointer_modifiers::pointer_modifiers;
#[cfg(test)]
pub(crate) use pointer_modifiers::set_test_current_modifiers;

/// Host hook to show a document when following an LSP location
/// (Go to Definition), modeled after the `window/showDocument` request.
///
/// https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#window_showDocument
///
/// Called before the built-in behavior. Return `true` if the host has shown
/// the document (e.g. opened a docs window for a virtual/external URI);
/// return `false` to fall through to the default handling (`external` URIs
/// open in the browser, anything else jumps within the current document).
pub type ShowDocumentHandler =
    Rc<dyn Fn(&lsp_types::ShowDocumentParams, &mut Window, &mut App) -> bool>;

/// CresoEdit patch: text and selections a host computes for an accepted
/// completion item (see [`CompletionInsertHandler`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionInsertion {
    /// Text that replaces the completed range.
    pub text: String,
    /// Byte range to replace instead of the completed range. Ignored unless it
    /// lies on character boundaries within the text.
    pub range: Option<std::ops::Range<usize>>,
    /// Byte ranges to select after the insertion; the first one becomes the
    /// primary selection, the others are added as extra cursors.
    pub selections: Vec<std::ops::Range<usize>>,
}

/// CresoEdit patch: lets the host expand an accepted completion item itself
/// (for example a snippet with placeholders). Receives the item, the byte
/// range it replaces, and the editor before the edit. Returning `None` keeps
/// the default insertion.
pub type CompletionInsertHandler = Rc<
    dyn Fn(
        &lsp_types::CompletionItem,
        std::ops::Range<usize>,
        &InputBaseState<EditorMode>,
    ) -> Option<CompletionInsertion>,
>;

/// LSP ServerCapabilities
///
/// https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#serverCapabilities
#[non_exhaustive]
pub struct Lsp {
    /// The completion provider.
    pub completion_provider: Option<Rc<dyn CompletionProvider>>,
    /// The code action providers.
    pub code_action_providers: Vec<Rc<dyn CodeActionProvider>>,
    /// The hover provider.
    pub hover_provider: Option<Rc<dyn HoverProvider>>,
    /// The definition provider.
    pub definition_provider: Option<Rc<dyn DefinitionProvider>>,
    /// Optional host hook to show documents for Go to Definition locations,
    /// following the `window/showDocument` request (see [`ShowDocumentHandler`]).
    ///
    /// https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#window_showDocument
    pub show_document: Option<ShowDocumentHandler>,
    /// CresoEdit patch: host hook for accepted completion items
    /// (see [`CompletionInsertHandler`]).
    pub completion_insert_handler: Option<CompletionInsertHandler>,

    /// Display options for the completion popover.
    pub completion_menu: CompletionMenuOptions,


    pub(crate) _hover_task: Task<Result<()>>,
    /// The request made by `ShowHover`, cancelled with the popover.
    pub(crate) _show_hover_task: Task<Result<()>>,
    pub(crate) _definition_task: Task<Result<()>>,
}

impl Default for Lsp {
    fn default() -> Self {
        Self {
            completion_provider: None,
            code_action_providers: vec![],
            hover_provider: None,
            definition_provider: None,
            completion_menu: CompletionMenuOptions::default(),
            show_document: None,
            completion_insert_handler: None,
            _hover_task: Task::ready(Ok(())),
            _show_hover_task: Task::ready(Ok(())),
            _definition_task: Task::ready(Ok(())),
        }
    }
}

impl Lsp {
    /// Reset all LSP states.
    pub(crate) fn reset(&mut self) {
        self._hover_task = Task::ready(Ok(()));
        self._show_hover_task = Task::ready(Ok(()));
        self._definition_task = Task::ready(Ok(()));
    }
}
