//! `when` conditions of view contributions, evaluated against the window's context.

use std::fmt;

/// What the window shows right now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowContext {
    /// The open project, if any.
    pub project: Option<ProjectContext>,
    /// The focused file editor, if any.
    pub active_file: Option<ActiveFile>,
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
    Language(String),
}

/// One `when` entry: a term, optionally negated with `!`. All entries of a view must hold.
///
/// Terms: `project` (a project is open), `remote` / `local` (an SSH or local project is open),
/// `file` (a file editor has focus) and `language:<key>` (the focused file has that language).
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
            _ => {
                let key = body.strip_prefix("language:").ok_or_else(invalid)?;
                let valid = !key.is_empty()
                    && key.len() <= 32
                    && key.bytes().all(|byte| {
                        byte.is_ascii_lowercase()
                            || byte.is_ascii_digit()
                            || b"-_+#".contains(&byte)
                    });
                if !valid {
                    return Err(invalid());
                }
                Term::Language(key.to_owned())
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
            Term::File => context.active_file.is_some(),
            Term::Language(key) => context
                .active_file
                .as_ref()
                .is_some_and(|file| file.language == *key),
        };
        value != self.negated
    }
}

/// Parses every entry of a `when` list.
///
/// # Errors
/// Returns the first invalid entry.
pub(super) fn parse_all(when: &[String]) -> Result<Vec<Condition>, InvalidCondition> {
    when.iter().map(|text| Condition::parse(text)).collect()
}

/// Whether all conditions hold.
pub(super) fn all_hold(conditions: &[Condition], context: &WindowContext) -> bool {
    conditions.iter().all(|condition| condition.holds(context))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(remote: Option<bool>, language: Option<&str>) -> WindowContext {
        WindowContext {
            project: remote.map(|remote| ProjectContext {
                root: "/p".into(),
                remote,
            }),
            active_file: language.map(|language| ActiveFile {
                path: "/p/a".into(),
                language: language.into(),
            }),
        }
    }

    #[test]
    fn terms_and_negation_follow_the_context() -> Result<(), InvalidCondition> {
        let when = parse_all(&["project".into(), "!remote".into(), "language:rust".into()])?;
        assert!(all_hold(&when, &context(Some(false), Some("rust"))));
        assert!(!all_hold(&when, &context(Some(true), Some("rust"))));
        assert!(!all_hold(&when, &context(Some(false), Some("toml"))));
        assert!(!all_hold(&when, &context(None, Some("rust"))));
        assert!(all_hold(&[], &WindowContext::default()));
        let remote = Condition::parse("remote")?;
        assert!(remote.holds(&context(Some(true), None)));
        assert!(!Condition::parse("local")?.holds(&context(None, None)));
        assert!(Condition::parse("!file")?.holds(&context(Some(true), None)));
        Ok(())
    }

    #[test]
    fn unknown_terms_are_rejected() {
        for text in [
            "",
            "!",
            "projects",
            "language:",
            "language:Rust",
            "file && project",
        ] {
            assert!(Condition::parse(text).is_err(), "{text}");
        }
    }
}
