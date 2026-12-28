// Modified for creso-kit; see kit/ORIGIN.md.
mod language_name;
pub use gpui_base::input::{
    Diagnostic, DiagnosticEntry, DiagnosticRelatedInformation, DiagnosticSet, DiagnosticSeverity,
    DiagnosticSummary, DiagnosticTag,
};
pub(crate) use language_name::language_name;

mod diagnostic_styles;
pub(crate) use diagnostic_styles::*;

mod input_adapter;
pub(crate) use input_adapter::input_highlighter_factory;

// The lighter highlighter, used when tree-sitter is not enabled.

// Native implementation with full tree-sitter support
mod highlighter;
mod languages;
mod registry;

pub(crate) use highlighter::parse_input_bytes;
pub use highlighter::*;
pub use languages::*;
pub use registry::*;

// Stub implementation (tree-sitter disabled)
