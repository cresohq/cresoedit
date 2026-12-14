//! The `[[language_tools]]` entry of a package manifest.

use creso_extension_api::language::TextScope;
use serde::Deserialize;

/// Most file types per tool.
const MAX_FILES: usize = 64;
/// Most tools per package.
pub const MAX_TOOLS: usize = 16;
/// Prefix of a file type given as a language key.
const LANGUAGE_PREFIX: &str = "language:";

/// A `[[language_tools]]` entry of a package manifest (`kind = "extension"`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageToolContribution {
    /// Id local to the package, sent when a file opens.
    pub id: String,
    /// File types the tool handles: `language:<key>` (`language:rust`) or file extensions
    /// without the dot (`md`), matched without case.
    pub files: Vec<String>,
    /// Whether the tool needs the full text or only the visible lines.
    #[serde(default)]
    pub text: TextScope,
}

impl LanguageToolContribution {
    /// Checks the id and the file types.
    ///
    /// # Errors
    /// Names the broken rule.
    pub fn validate(&self) -> Result<(), String> {
        if !creso_extension_api::session::valid_name(&self.id) {
            return Err(format!("invalid language tool id “{}”", self.id));
        }
        if self.files.is_empty() || self.files.len() > MAX_FILES {
            return Err(format!(
                "language tool “{}” needs 1 to {MAX_FILES} file types",
                self.id
            ));
        }
        if let Some(file) = self.files.iter().find(|file| !valid_file_type(file)) {
            return Err(format!(
                "invalid file type “{file}” for language tool “{}”",
                self.id
            ));
        }
        Ok(())
    }

    /// Whether the tool handles a file named `name` whose language key is `language`.
    pub fn matches(&self, name: &str, language: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        self.files.iter().any(|file| {
            file.strip_prefix(LANGUAGE_PREFIX).map_or_else(
                || {
                    lower
                        .strip_suffix(&file.to_ascii_lowercase())
                        .and_then(|stem| stem.strip_suffix('.'))
                        .is_some()
                },
                |key| key == language,
            )
        })
    }
}

/// Checks the `[[language_tools]]` entries of one manifest.
///
/// # Errors
/// The manifest field and the broken rule.
pub fn validate_all(tools: &[LanguageToolContribution]) -> Result<(), (String, String)> {
    let mut ids = std::collections::HashSet::new();
    if tools.len() > MAX_TOOLS || !tools.iter().all(|tool| ids.insert(&tool.id)) {
        return Err((
            "language_tools".into(),
            format!("use at most {MAX_TOOLS} tools with unique ids"),
        ));
    }
    tools.iter().enumerate().try_for_each(|(index, tool)| {
        tool.validate()
            .map_err(|error| (format!("language_tools[{index}]"), error))
    })
}

fn valid_file_type(file: &str) -> bool {
    let (body, language) = file
        .strip_prefix(LANGUAGE_PREFIX)
        .map_or((file, false), |key| (key, true));
    !body.is_empty()
        && body.len() <= 32
        && !body.starts_with('.')
        && body.chars().all(|c| {
            if language {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '+')
            } else {
                c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(files: &[&str]) -> LanguageToolContribution {
        LanguageToolContribution {
            id: "lint".into(),
            files: files.iter().map(|file| (*file).to_owned()).collect(),
            text: TextScope::Full,
        }
    }

    #[test]
    fn matches_language_keys_and_extensions_without_case() {
        let lint = tool(&["language:rust", "md", "tar.gz"]);
        assert!(lint.validate().is_ok());
        assert!(lint.matches("main.rs", "rust"));
        assert!(lint.matches("README.MD", "markdown"));
        assert!(lint.matches("x.tar.gz", "plain"));
        assert!(!lint.matches("md", "plain"));
        assert!(!lint.matches("main.py", "python"));
    }

    #[test]
    fn rejects_bad_ids_and_file_types() {
        assert!(tool(&[]).validate().is_err());
        assert!(tool(&["language:"]).validate().is_err());
        assert!(tool(&["language:Rust"]).validate().is_err());
        assert!(tool(&[".md"]).validate().is_err());
        assert!(tool(&["m d"]).validate().is_err());
        let mut bad_id = tool(&["md"]);
        bad_id.id = "Lint".into();
        assert!(bad_id.validate().is_err());
        assert!(tool(&["language:c++"]).validate().is_ok());
    }

    #[test]
    fn text_defaults_to_the_visible_lines() -> Result<(), toml::de::Error> {
        let parsed: LanguageToolContribution = toml::from_str("id = \"lint\"\nfiles = [\"md\"]")?;
        assert_eq!(parsed.text, TextScope::Visible);
        Ok(())
    }
}
