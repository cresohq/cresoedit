//! The `[[language_tools]]` entry of a package manifest.

use creso_extension_api::language::TextScope;
use creso_extension_api::language::assist::{MAX_TRIGGER_CHARACTERS, valid_trigger};
use serde::Deserialize;

/// Most file types per tool.
const MAX_FILES: usize = 64;
/// Most tools per package.
pub const MAX_TOOLS: usize = 16;
/// Prefix of a file type given as a language key.
const LANGUAGE_PREFIX: &str = "language:";
/// File type that matches every file with a path.
const ANY_FILE: &str = "*";

/// A `[[language_tools]]` entry of a package manifest (`kind = "extension"`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a flat manifest key; serde flatten cannot group them with deny_unknown_fields"
)]
pub struct LanguageToolContribution {
    /// Id local to the package, sent when a file opens.
    pub id: String,
    /// File types the tool handles: `language:<key>` (`language:rust`), file extensions
    /// without the dot (`md`), matched without case, or `*` for every file.
    pub files: Vec<String>,
    /// Whether the tool needs the full text or only the visible lines.
    #[serde(default)]
    pub text: TextScope,
    /// Whether the tool offers completions (`language.complete`).
    #[serde(default)]
    pub completion: bool,
    /// Characters that open the completion popup when typed, for example `"."`. Words open it
    /// anyway. Only with `completion`.
    #[serde(default)]
    pub trigger_characters: Vec<String>,
    /// Whether the tool formats documents (`language.format`).
    #[serde(default)]
    pub formatting: bool,
    /// Whether the tool reports color literals (`language.colors`). Such a tool only receives
    /// files the user's color allowlist allows; its problems are ignored.
    #[serde(default)]
    pub colors: bool,
    /// Whether the tool answers Go to Definition (`language.definition`).
    #[serde(default)]
    pub definition: bool,
    /// Whether the tool answers Find References (`language.references`).
    #[serde(default)]
    pub references: bool,
    /// Whether the tool answers Rename Symbol (`language.rename`).
    #[serde(default)]
    pub rename: bool,
    /// Whether the tool publishes editor decorations (`language.decorations`).
    #[serde(default)]
    pub decorations: bool,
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
        if self.colors && (self.definition || self.references || self.rename || self.decorations) {
            return Err(format!(
                "color tool “{}” cannot also offer navigation or decorations; declare a second tool",
                self.id
            ));
        }
        if !self.trigger_characters.is_empty() && !self.completion {
            return Err(format!(
                "language tool “{}” declares trigger characters without completion",
                self.id
            ));
        }
        if self.trigger_characters.len() > MAX_TRIGGER_CHARACTERS
            || !self
                .trigger_characters
                .iter()
                .all(|trigger| valid_trigger(trigger))
        {
            return Err(format!(
                "language tool “{}” needs at most {MAX_TRIGGER_CHARACTERS} trigger characters, \
                 each one character that is not a letter, digit, underscore or space",
                self.id
            ));
        }
        Ok(())
    }

    /// Whether the tool handles a file named `name` whose language key is `language`.
    pub fn matches(&self, name: &str, language: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        self.files.iter().any(|file| {
            if file == ANY_FILE {
                return true;
            }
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
    if file == ANY_FILE {
        return true;
    }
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
            completion: false,
            trigger_characters: Vec::new(),
            formatting: false,
            colors: false,
            definition: false,
            references: false,
            rename: false,
            decorations: false,
        }
    }

    #[test]
    fn a_star_matches_every_file() {
        let colors = tool(&["*"]);
        assert!(colors.validate().is_ok());
        assert!(colors.matches("theme.json", "json"));
        assert!(colors.matches("Makefile", "plain"));
        assert!(tool(&["*.md"]).validate().is_err());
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
    fn trigger_characters_need_completion_and_one_character_each() {
        let mut complete = tool(&["md"]);
        complete.trigger_characters = vec![".".into()];
        assert!(complete.validate().is_err());
        complete.completion = true;
        assert!(complete.validate().is_ok());
        complete.trigger_characters = vec!["::".into()];
        assert!(complete.validate().is_err());
        complete.trigger_characters = vec!["a".into()];
        assert!(complete.validate().is_err());
    }

    #[test]
    fn color_tools_offer_no_navigation_or_decorations() {
        let mut colors = tool(&["*"]);
        colors.colors = true;
        assert!(colors.validate().is_ok());
        colors.decorations = true;
        assert!(colors.validate().is_err());
        colors.decorations = false;
        colors.rename = true;
        assert!(colors.validate().is_err());
    }

    #[test]
    fn text_defaults_to_the_visible_lines() -> Result<(), toml::de::Error> {
        let parsed: LanguageToolContribution = toml::from_str("id = \"lint\"\nfiles = [\"md\"]")?;
        assert_eq!(parsed.text, TextScope::Visible);
        assert!(!parsed.completion && !parsed.formatting && !parsed.colors);
        let parsed: LanguageToolContribution = toml::from_str(
            "id = \"fmt\"\nfiles = [\"md\"]\ncompletion = true\ntrigger_characters = [\".\"]\nformatting = true\ncolors = true",
        )?;
        assert!(parsed.completion && parsed.formatting && parsed.colors);
        assert!(!parsed.definition && !parsed.references && !parsed.rename && !parsed.decorations);
        assert_eq!(parsed.trigger_characters, ["."]);
        let parsed: LanguageToolContribution = toml::from_str(
            "id = \"nav\"\nfiles = [\"md\"]\ndefinition = true\nreferences = true\nrename = true\ndecorations = true",
        )?;
        assert!(parsed.definition && parsed.references && parsed.rename && parsed.decorations);
        Ok(())
    }
}
