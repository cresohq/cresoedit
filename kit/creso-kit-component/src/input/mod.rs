// Modified for creso-kit; see kit/ORIGIN.md.
mod clear_button;
mod gutter_style;
mod input;
mod token;
pub use gpui_base::input::{
    ActivateToken, InlineToken, InlineTokenClickEvent, InlineTokenContext, InlineTokenError,
    InlineTokenSpan, InputContent,
};
pub use token::InputToken;
pub mod language_config;
mod overlay;
pub(crate) mod popovers;
mod syntax_context;

pub(crate) use clear_button::*;
pub use gpui_base::input::CursorBlink;
/// The shared editing engine. Internal to the framework: components reach it
/// through the concrete state of their control, never across the public API.
pub(crate) use gpui_base::input::InputBaseState;
pub use gpui_base::input::{
    Backspace, BufferPoint, CodeActionItem, CodeActionProvider, CompletionMenuOptions,
    CompletionProvider, Copy, Cut, DefinitionProvider, Delete, DeleteToBeginningOfLine,
    DeleteToEndOfLine, DeleteToNextWordEnd, DeleteToPreviousWordStart, DisplayMap, DisplayPoint,
    EditorState, Enter, Escape, FoldRange, GoToDefinition, GutterColumn, GutterDecoration,
    GutterDecorationCollection, HighlightStyleResolver, HoverPopoverState, HoverProvider, Indent,
    IndentInline, InputEdit, InputEditsEvent, InputEvent, InputHighlighter,
    InputHighlighterFactory, InputHit, InputHitArea, InputState, LineDecoration,
    LineDecorationCollection, LineDecorationProvider, Lsp, MoveDown, MoveEnd, MoveHome, MoveLeft,
    MovePageDown, MovePageUp, MoveRight, MoveToEnd, MoveToEndOfLine, MoveToNextWord,
    MoveToPreviousWord, MoveToStart, MoveToStartOfLine, MoveUp, Outdent, OutdentInline, Paste,
    Point, PrepaintCaretGeometry, RangeDecoration, RangeDecorationCollection, Redo, Rope, RopeExt,
    Search, SelectAll, SelectToEnd, SelectToEndOfLine, SelectToNextWordEnd,
    SelectToPreviousWordStart, SelectToStart, SelectToStartOfLine, Selection, ShowCharacterPalette,
    ShowCompletions, ShowDocumentHandler, ShowHover, Spacer, SpacerProvider, TabSize,
    TextDecoration, TextDecorationCollection, TextareaState, ToggleCodeActions, Undo,
    WrappingIndent, highlight_prefix,
};
pub use gpui_base::input::{EditorMode, InputMode, InputModeKind, TextareaMode};
pub(crate) use gutter_style::GutterLineNumbers;
#[doc(hidden)]
mod editor;
mod state;
mod textarea;
pub use editor::Editor;
pub use gpui_base::input::{
    AutoClosingPair, BracketPair, IndentationRules, LanguageProvider, SyntaxContext,
    SyntaxContextProvider, set_language_provider,
};
pub use input::*;
pub use lsp_types::Position;
pub use state::AnyInputState;
pub(crate) use state::WeakInputState;
pub use textarea::Textarea;

pub(crate) fn init(cx: &mut gpui::App) {
    language_config::init(cx);
}
