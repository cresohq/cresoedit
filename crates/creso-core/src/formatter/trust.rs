//! The user's choice about running a formatter that belongs to a project.
//!
//! A cloned repository can ship its own `node_modules/.bin/prettier`. CresoEdit runs it only
//! after the user allowed it for that project; the answer is stored per project in the local
//! (not shared) part of `config.toml`.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Whether a project's own formatter binary may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalFormatterChoice {
    /// Run the project's own formatter.
    Allow,
    /// Never run it: format with the formatter installed on this computer instead.
    Deny,
}

/// Choices per project folder, keyed by [`local_formatter_key`].
pub type LocalFormatterChoices = BTreeMap<String, LocalFormatterChoice>;

/// The key a choice for the project folder `scope` is stored under.
#[must_use]
pub fn local_formatter_key(scope: &Path) -> String {
    scope.to_string_lossy().into_owned()
}

/// The stored choice for the project folder `scope`, or `None` when the user was not asked yet.
#[must_use]
pub fn local_formatter_choice(
    choices: &LocalFormatterChoices,
    scope: &Path,
) -> Option<LocalFormatterChoice> {
    choices.get(&local_formatter_key(scope)).copied()
}

/// What a project brings that runs code when Prettier formats one of its files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectCode {
    /// The project's own formatter executable (`node_modules/.bin/prettier`).
    Binary,
    /// A config that runs code: a JavaScript/TypeScript config file, plugins, or a shared
    /// config module.
    Config,
}

impl ProjectCode {
    /// How messages name it, for example "own prettier" or "prettier config".
    #[must_use]
    pub fn label(self, tool: &str) -> String {
        match self {
            Self::Binary => format!("own {tool}"),
            Self::Config => format!("{tool} config"),
        }
    }
}
