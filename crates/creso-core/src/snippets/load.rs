//! Loading snippet files from the user and project directories.
//!
//! All functions here do blocking file I/O; the UI must call them on the
//! background executor and only when snippets are first needed.

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::file::{
    Snippet, SnippetError, SnippetLoad, SnippetSource, parse_global_snippet_file,
    parse_language_snippet_file,
};
use crate::paths::app_support_dir;

/// Name of the user snippet directory inside the app support directory.
pub const USER_SNIPPETS_DIR_NAME: &str = "snippets";
/// Extension of global (multi-language) snippet files.
const GLOBAL_SNIPPETS_EXTENSION: &str = "code-snippets";

/// `<app_support_dir>/snippets`.
#[must_use]
pub fn user_snippets_dir() -> PathBuf {
    app_support_dir().join(USER_SNIPPETS_DIR_NAME)
}

/// `<project_root>/.vscode`.
#[must_use]
pub fn project_snippets_dir(project_root: &Path) -> PathBuf {
    project_root.join(".vscode")
}

/// Loads `<language>.json` and `*.code-snippets` files from a user snippet
/// directory. A missing directory yields an empty result.
#[must_use]
pub fn load_user_snippets(dir: &Path) -> SnippetLoad {
    load_dir(dir, SnippetSource::User, true)
}

/// Loads `<project_root>/.vscode/*.code-snippets`. A missing directory yields
/// an empty result.
#[must_use]
pub fn load_project_snippets(project_root: &Path) -> SnippetLoad {
    load_dir(
        &project_snippets_dir(project_root),
        SnippetSource::Project,
        false,
    )
}

/// Combines project and user snippets. A project snippet replaces every user
/// snippet with the same name and the same prefixes. Project snippets come first.
#[must_use]
pub fn merge_snippets(project: Vec<Snippet>, user: Vec<Snippet>) -> Vec<Snippet> {
    let overridden: HashSet<(String, Vec<String>)> = project
        .iter()
        .map(|snippet| (snippet.name.clone(), snippet.prefixes.clone()))
        .collect();
    let mut merged = project;
    merged.extend(
        user.into_iter().filter(|snippet| {
            !overridden.contains(&(snippet.name.clone(), snippet.prefixes.clone()))
        }),
    );
    merged
}

fn load_dir(dir: &Path, source: SnippetSource, allow_language_files: bool) -> SnippetLoad {
    let mut load = SnippetLoad::default();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return load,
        Err(source) => {
            load.errors.push(SnippetError::Io {
                path: dir.to_path_buf(),
                source,
            });
            return load;
        }
    };
    let mut files: Vec<(PathBuf, bool)> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter_map(|path| {
            let extension = path.extension()?.to_str()?;
            if extension == GLOBAL_SNIPPETS_EXTENSION {
                Some((path, false))
            } else if allow_language_files && extension == "json" {
                Some((path, true))
            } else {
                None
            }
        })
        .filter(|(path, _)| path.is_file())
        .collect();
    files.sort();
    for (path, is_language_file) in files {
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(source) => {
                load.errors.push(SnippetError::Io { path, source });
                continue;
            }
        };
        let parsed = if is_language_file {
            parse_language_snippet_file(&path, &text, source)
        } else {
            parse_global_snippet_file(&path, &text, source)
        };
        load.extend(parsed);
    }
    load
}
