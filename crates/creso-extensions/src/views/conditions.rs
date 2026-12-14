//! `when` conditions of views and commands, evaluated against the window's context.

use std::fmt;

/// What the window shows right now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowContext {
    /// The open project, if any.
    pub project: Option<ProjectContext>,
    /// The focused file editor, if any.
    pub active_file: Option<ActiveFile>,
    /// The item a context menu was opened on (Explorer row or tab). File terms test it instead
    /// of the focused file when it is set.
    pub target: Option<MenuTarget>,
    /// Whether the focused editor has a non-empty selection (editor context menu only).
    pub selection: bool,
}

/// The Explorer item or tab a context menu belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuTarget {
    /// Path of the file or folder.
    pub path: String,
    /// Whether the path is a folder.
    pub is_folder: bool,
    /// Editor language key of a file.
    pub language: String,
}

/// The window's project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectContext {
    /// Root folder, local path or `ssh://host/path`.
    pub root: String,
    /// Whether the project lives on an SSH host.
    pub remote: bool,
}

/// The focused file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveFile {
    /// Path of the file.
    pub path: String,
    /// Editor language key.
    pub language: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Term {
    Project,
    Remote,
    Local,
    File,
    Folder,
    Selection,
    Language(String),
    Extension(String),
}

/// The file the file terms look at: the menu target when there is one, else the focused file.
fn subject(context: &WindowContext) -> Option<(&str, &str)> {
    match &context.target {
        Some(target) if target.is_folder => None,
        Some(target) => Some((target.path.as_str(), target.language.as_str())),
        None => context
            .active_file
            .as_ref()
            .map(|file| (file.path.as_str(), file.language.as_str())),
    }
}

/// Whether `path` ends in `.<extension>`, ignoring case.
fn has_extension(path: &str, extension: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.rsplit_once('.')
        .is_some_and(|(stem, found)| !stem.is_empty() && found.eq_ignore_ascii_case(extension))
}

/// Keys of `language:` and `extension:`: short, lowercase, no separators.
fn valid_key(key: &str, extra: &[u8]) -> bool {
    !key.is_empty()
        && key.len() <= 32
        && key
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || extra.contains(&byte))
}

/// One `when` entry: a term, optionally negated with `!`. All entries must hold.
///
/// Terms: `project` (a project is open), `remote` / `local` (an SSH or local project is open),
/// `file` (a file editor has focus, or the menu belongs to a file), `language:<key>` and
/// `extension:<ext>` (that file has the language or file extension). Commands also accept
/// `folder` (the menu belongs to a folder) and `selection` (the editor has a selection).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condition {
    negated: bool,
    term: Term,
}

/// A `when` entry that is not one of the documented terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidCondition(pub String);

impl fmt::Display for InvalidCondition {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "unknown view condition “{}”", self.0)
    }
}

impl Condition {
    /// Parses one `when` entry.
    ///
    /// # Errors
    /// Fails for unknown terms and invalid language keys.
    pub fn parse(text: &str) -> Result<Self, InvalidCondition> {
        let invalid = || InvalidCondition(text.chars().take(64).collect());
        let (negated, body) = text
            .strip_prefix('!')
            .map_or((false, text), |rest| (true, rest));
        let term = match body {
            "project" => Term::Project,
            "remote" => Term::Remote,
            "local" => Term::Local,
            "file" => Term::File,
            "folder" => Term::Folder,
            "selection" => Term::Selection,
            _ => {
                if let Some(key) = body.strip_prefix("language:") {
                    if !valid_key(key, b"-_+#") {
                        return Err(invalid());
                    }
                    Term::Language(key.to_owned())
                } else if let Some(key) = body.strip_prefix("extension:") {
                    if !valid_key(key, b"-_+") {
                        return Err(invalid());
                    }
                    Term::Extension(key.to_owned())
                } else {
                    return Err(invalid());
                }
            }
        };
        Ok(Self { negated, term })
    }

    /// Whether the condition holds in `context`.
    pub fn holds(&self, context: &WindowContext) -> bool {
        let value = match &self.term {
            Term::Project => context.project.is_some(),
            Term::Remote => context
                .project
                .as_ref()
                .is_some_and(|project| project.remote),
            Term::Local => context
                .project
                .as_ref()
                .is_some_and(|project| !project.remote),
            Term::File => subject(context).is_some(),
            Term::Folder => context
                .target
                .as_ref()
                .is_some_and(|target| target.is_folder),
            Term::Selection => context.selection,
            Term::Language(key) => subject(context).is_some_and(|(_, language)| language == key),
            Term::Extension(key) => {
                subject(context).is_some_and(|(path, _)| has_extension(path, key))
            }
        };
        value != self.negated
    }

    /// Whether the term only makes sense for context menus (`folder`, `selection`).
    pub const fn menu_only(&self) -> bool {
        matches!(self.term, Term::Folder | Term::Selection)
    }
}

/// Parses every entry of a `when` list.
///
/// # Errors
/// Returns the first invalid entry.
pub fn parse_all(when: &[String]) -> Result<Vec<Condition>, InvalidCondition> {
    when.iter().map(|text| Condition::parse(text)).collect()
}

/// Whether all conditions hold.
pub fn all_hold(conditions: &[Condition], context: &WindowContext) -> bool {
    conditions.iter().all(|condition| condition.holds(context))
}

#[cfg(test)]
mod tests;
