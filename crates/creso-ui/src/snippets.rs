//! Snippets in the editor: lazy snippet library, completion insertion with
//! placeholders, the placeholder session per editor, and the Configure Snippets
//! command.

mod configure;
mod insert;
mod library;
mod session;

pub(crate) use configure::configure_snippets;
pub(crate) use insert::insert_handler;
pub(crate) use library::{SnippetLibraryHandle, fetch_snippets, snippet_query};
pub(crate) use session::{
    SnippetSessionHandle, apply_session_edits, end_session_outside, end_snippet_session,
    escape_snippet_session, move_snippet_stop,
};
