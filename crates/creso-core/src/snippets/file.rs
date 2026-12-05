//! Parsing of VS Code snippet files (`<language>.json`, `*.code-snippets`).

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use thiserror::Error;

use super::jsonc::jsonc_to_json;
use crate::LanguageId;

/// Where a snippet was loaded from; used for precedence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SnippetSource {
    /// User-wide snippets in the app support directory.
    User,
    /// Snippets from a project's `.vscode` directory.
    Project,
}

/// Languages a snippet applies to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnippetScope {
    /// No `scope` given in a `*.code-snippets` file: every language.
    AllLanguages,
    /// Only these languages (from the file name or the `scope` field). Empty
    /// when every listed scope is unknown, so the snippet matches nothing.
    Languages(Vec<LanguageId>),
}

/// One snippet definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    /// Key of the entry in the snippet file.
    pub name: String,
    /// Completion triggers; may be empty (insertable by name only).
    pub prefixes: Vec<String>,
    /// Raw body (array bodies joined with `\n`); see [`super::SnippetBody`].
    pub body: String,
    /// Optional description shown next to the completion.
    pub description: Option<String>,
    /// Languages the snippet applies to.
    pub scope: SnippetScope,
    /// User or project snippet.
    pub source: SnippetSource,
    /// File the snippet was read from.
    pub path: PathBuf,
}

impl Snippet {
    /// Whether this snippet is offered in documents of `language`.
    #[must_use]
    pub fn applies_to(&self, language: LanguageId) -> bool {
        match &self.scope {
            SnippetScope::AllLanguages => true,
            SnippetScope::Languages(languages) => languages.contains(&language),
        }
    }
}

/// Reason a single snippet entry was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum EntryProblem {
    /// The entry value is not a JSON object.
    #[error("entry must be an object")]
    NotAnObject,
    /// `prefix` is neither a string nor an array of strings.
    #[error("`prefix` must be a string or an array of strings")]
    InvalidPrefix,
    /// `body` is missing.
    #[error("`body` is missing")]
    MissingBody,
    /// `body` is neither a string nor an array of strings.
    #[error("`body` must be a string or an array of strings")]
    InvalidBody,
    /// `description` is not a string.
    #[error("`description` must be a string")]
    InvalidDescription,
    /// `scope` is not a string.
    #[error("`scope` must be a comma-separated string")]
    InvalidScope,
}

/// Error for one snippet file or one entry in it.
#[derive(Debug, Error)]
pub enum SnippetError {
    /// Reading the file or directory failed.
    #[error("failed to read snippets from {path}: {source}")]
    Io {
        /// File or directory that failed.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The file is not valid JSON (after removing comments and trailing commas).
    #[error("invalid JSON in snippet file {path}: {source}")]
    InvalidJson {
        /// Snippet file.
        path: PathBuf,
        /// Parser error.
        #[source]
        source: serde_json::Error,
    },
    /// The top-level value is not an object.
    #[error("snippet file {path} must contain a JSON object")]
    NotAnObject {
        /// Snippet file.
        path: PathBuf,
    },
    /// A `<language>.json` file names a language CresoEdit does not know.
    #[error("snippet file {path} is for unknown language `{language}`")]
    UnknownLanguage {
        /// Snippet file.
        path: PathBuf,
        /// File stem that did not map to a language.
        language: String,
    },
    /// One entry is malformed; the rest of the file still loads.
    #[error("invalid snippet `{name}` in {path}: {problem}")]
    InvalidEntry {
        /// Snippet file.
        path: PathBuf,
        /// Entry key.
        name: String,
        /// What is wrong with the entry.
        problem: EntryProblem,
    },
}

/// Snippets and per-file/per-entry errors from one or more files.
#[derive(Debug, Default)]
pub struct SnippetLoad {
    /// Valid snippets.
    pub snippets: Vec<Snippet>,
    /// Errors for files or entries that could not be loaded.
    pub errors: Vec<SnippetError>,
}

impl SnippetLoad {
    /// Appends another load result.
    pub fn extend(&mut self, other: Self) {
        self.snippets.extend(other.snippets);
        self.errors.extend(other.errors);
    }
}

/// Parses a `<language>.json` snippet file; every entry applies to that
/// language and `scope` fields are ignored (as in VS Code).
#[must_use]
pub fn parse_language_snippet_file(path: &Path, text: &str, source: SnippetSource) -> SnippetLoad {
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    let Some(language) = LanguageId::from_vscode_id(stem) else {
        return SnippetLoad {
            snippets: Vec::new(),
            errors: vec![SnippetError::UnknownLanguage {
                path: path.to_path_buf(),
                language: stem.to_owned(),
            }],
        };
    };
    parse_entries(path, text, source, Some(language))
}

/// Parses a `*.code-snippets` file; entries are filtered by their `scope`.
#[must_use]
pub fn parse_global_snippet_file(path: &Path, text: &str, source: SnippetSource) -> SnippetLoad {
    parse_entries(path, text, source, None)
}

fn parse_entries(
    path: &Path,
    text: &str,
    source: SnippetSource,
    language: Option<LanguageId>,
) -> SnippetLoad {
    let mut load = SnippetLoad::default();
    let root = match serde_json::from_str::<Value>(&jsonc_to_json(text)) {
        Ok(Value::Object(root)) => root,
        Ok(_) => {
            load.errors.push(SnippetError::NotAnObject {
                path: path.to_path_buf(),
            });
            return load;
        }
        Err(source) => {
            load.errors.push(SnippetError::InvalidJson {
                path: path.to_path_buf(),
                source,
            });
            return load;
        }
    };
    for (name, value) in root {
        match parse_entry(&value, language) {
            Ok(entry) => load.snippets.push(Snippet {
                name,
                prefixes: entry.prefixes,
                body: entry.body,
                description: entry.description,
                scope: entry.scope,
                source,
                path: path.to_path_buf(),
            }),
            Err(problem) => load.errors.push(SnippetError::InvalidEntry {
                path: path.to_path_buf(),
                name,
                problem,
            }),
        }
    }
    load
}

struct Entry {
    prefixes: Vec<String>,
    body: String,
    description: Option<String>,
    scope: SnippetScope,
}

fn parse_entry(value: &Value, language: Option<LanguageId>) -> Result<Entry, EntryProblem> {
    let object = value.as_object().ok_or(EntryProblem::NotAnObject)?;
    let prefixes = match object.get("prefix") {
        None | Some(Value::Null) => Vec::new(),
        Some(value) => string_or_list(value).ok_or(EntryProblem::InvalidPrefix)?,
    };
    let body = string_or_list(object.get("body").ok_or(EntryProblem::MissingBody)?)
        .ok_or(EntryProblem::InvalidBody)?
        .join("\n");
    let description = optional_string(object, "description", EntryProblem::InvalidDescription)?;
    let scope = match language {
        Some(language) => SnippetScope::Languages(vec![language]),
        None => match optional_string(object, "scope", EntryProblem::InvalidScope)? {
            Some(scope) if !scope.trim().is_empty() => SnippetScope::Languages(parse_scope(&scope)),
            _ => SnippetScope::AllLanguages,
        },
    };
    Ok(Entry {
        prefixes,
        body,
        description,
        scope,
    })
}

/// Maps a comma-separated VS Code `scope` to languages, skipping unknown ids
/// and duplicates.
#[must_use]
pub fn parse_scope(scope: &str) -> Vec<LanguageId> {
    let mut languages = Vec::new();
    for language in scope.split(',').filter_map(LanguageId::from_vscode_id) {
        if !languages.contains(&language) {
            languages.push(language);
        }
    }
    languages
}

fn string_or_list(value: &Value) -> Option<Vec<String>> {
    match value {
        Value::String(text) => Some(vec![text.clone()]),
        Value::Array(items) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect(),
        _ => None,
    }
}

fn optional_string(
    object: &Map<String, Value>,
    key: &str,
    problem: EntryProblem,
) -> Result<Option<String>, EntryProblem> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(problem),
    }
}
