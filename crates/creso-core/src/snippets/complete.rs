//! Helpers for offering snippets in the completion menu and inserting them.

use super::body::IndentUnit;
use super::file::Snippet;
use crate::LanguageId;

/// Content written to a new user snippet file.
pub const EMPTY_SNIPPET_FILE: &str = "{}\n";

/// One snippet offered for a typed prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnippetMatch<'a> {
    /// The snippet prefix that matched (shown as the completion label).
    pub prefix: &'a str,
    /// The matching snippet.
    pub snippet: &'a Snippet,
}

/// Snippets for `language` with a prefix that starts with `typed`.
///
/// Case-sensitive matches come first, then case-insensitive ones; inside each
/// group shorter prefixes come first, then alphabetical order. A snippet with
/// several matching prefixes appears once per prefix. An empty `typed` matches
/// nothing.
#[must_use]
pub fn match_snippets<'a>(
    snippets: &'a [Snippet],
    language: LanguageId,
    typed: &str,
    limit: usize,
) -> Vec<SnippetMatch<'a>> {
    if typed.is_empty() || limit == 0 {
        return Vec::new();
    }
    let typed_lower = typed.to_lowercase();
    let mut matches: Vec<(bool, SnippetMatch<'a>)> = snippets
        .iter()
        .filter(|snippet| snippet.applies_to(language))
        .flat_map(|snippet| {
            snippet
                .prefixes
                .iter()
                .map(move |prefix| (prefix.as_str(), snippet))
        })
        .filter_map(|(prefix, snippet)| {
            let exact = prefix.starts_with(typed);
            (exact || prefix.to_lowercase().starts_with(&typed_lower))
                .then_some((!exact, SnippetMatch { prefix, snippet }))
        })
        .collect();
    matches.sort_by(|(a_loose, a), (b_loose, b)| {
        a_loose
            .cmp(b_loose)
            .then_with(|| a.prefix.len().cmp(&b.prefix.len()))
            .then_with(|| a.prefix.cmp(b.prefix))
            .then_with(|| a.snippet.name.cmp(&b.snippet.name))
    });
    matches
        .into_iter()
        .take(limit)
        .map(|(_, matched)| matched)
        .collect()
}

/// Indent unit for a body's leading tabs from editor indent settings.
#[must_use]
pub fn indent_unit(tab_size: usize, hard_tabs: bool) -> IndentUnit {
    if hard_tabs {
        IndentUnit::Tab
    } else {
        IndentUnit::Spaces(tab_size.max(1))
    }
}

/// VS Code language id used as the user snippet file name (`<id>.json`).
#[must_use]
pub const fn snippet_language_id(language: LanguageId) -> &'static str {
    match language {
        LanguageId::Rust => "rust",
        LanguageId::TypeScript => "typescript",
        LanguageId::Tsx => "typescriptreact",
        LanguageId::JavaScript => "javascript",
        LanguageId::Jsx => "javascriptreact",
        LanguageId::Php => "php",
        LanguageId::Python => "python",
        LanguageId::Go => "go",
        LanguageId::Shell => "shellscript",
        LanguageId::Fish => "fish",
        LanguageId::Sql => "sql",
        LanguageId::Json => "json",
        LanguageId::Toml => "toml",
        LanguageId::Yaml => "yaml",
        LanguageId::Markdown => "markdown",
        LanguageId::Html => "html",
        LanguageId::Xml => "xml",
        LanguageId::Xliff => "xliff",
        LanguageId::Css => "css",
        LanguageId::Less => "less",
        LanguageId::Scss => "scss",
        LanguageId::C => "c",
        LanguageId::Cpp => "cpp",
        LanguageId::CSharp => "csharp",
        LanguageId::Java => "java",
        LanguageId::Kotlin => "kotlin",
        LanguageId::Swift => "swift",
        LanguageId::Ruby => "ruby",
        LanguageId::Lua => "lua",
        LanguageId::Zig => "zig",
        LanguageId::Blood => "blood",
        LanguageId::Pack(pack) => pack.spec().id,
        LanguageId::Dockerfile => "dockerfile",
        LanguageId::Hcl => "terraform",
        LanguageId::Make => "makefile",
        LanguageId::Cmake => "cmake",
        LanguageId::PlainText => "plaintext",
    }
}

/// File name of the user snippet file for `language`.
#[must_use]
pub fn user_snippet_file_name(language: LanguageId) -> String {
    format!("{}.json", snippet_language_id(language))
}

/// Whether `path` is a snippet file the loader reads (`*.json` in the user
/// snippet directory or `*.code-snippets` anywhere).
#[must_use]
pub fn is_snippet_file(path: &std::path::Path, user_dir: &std::path::Path) -> bool {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("code-snippets") => true,
        Some("json") => path.parent() == Some(user_dir),
        _ => false,
    }
}

#[cfg(test)]
mod tests;
