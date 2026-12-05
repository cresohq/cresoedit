//! VS Code-compatible snippets: file parsing, loading, and body expansion.
//!
//! Snippets come from `<app_support_dir>/snippets/` (`<language>.json` and
//! `*.code-snippets`) and from `<project>/.vscode/*.code-snippets`. Project
//! snippets win over user snippets with the same name and prefixes.

mod body;
mod complete;
mod file;
mod jsonc;
mod load;
mod session;

pub use body::{ExpandOptions, ExpandedSnippet, IndentUnit, SnippetBody, TabStop, expand_body};
pub use complete::{
    EMPTY_SNIPPET_FILE, SnippetMatch, indent_unit, is_snippet_file, match_snippets,
    snippet_language_id, user_snippet_file_name,
};
pub use file::{
    EntryProblem, Snippet, SnippetError, SnippetLoad, SnippetScope, SnippetSource,
    parse_global_snippet_file, parse_language_snippet_file, parse_scope,
};
pub use jsonc::jsonc_to_json;
pub use load::{
    USER_SNIPPETS_DIR_NAME, ensure_user_snippet_file, load_project_snippets, load_user_snippets,
    merge_snippets, project_snippets_dir, user_snippets_dir,
};
pub use session::{SnippetEdit, SnippetSession, SnippetStart, StopMove, shrink_edit};

#[cfg(test)]
mod tests;
