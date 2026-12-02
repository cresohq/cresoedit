//! Saved text snippets for the agent chat composer.

use std::{collections::BTreeMap, ops::Range};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// App-wide chat skills, ordered by command name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PromptSkills(BTreeMap<String, String>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PromptSkillError {
    #[error("Use /skill NAME or /skill create NAME.")]
    InvalidCommand,
    #[error("Use letters A–Z, digits, hyphens, or underscores for the skill name.")]
    InvalidName,
    #[error("The name ‘create’ is reserved for /skill create.")]
    ReservedName,
    #[error("Enter the text to insert into the chat.")]
    EmptyText,
    #[error("A skill with this name already exists.")]
    DuplicateName,
    #[error("This skill changed while you were editing it. Reopen it to try again.")]
    Changed,
}

fn validate_name(name: &str) -> Result<(), PromptSkillError> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_'))
    {
        return Err(PromptSkillError::InvalidName);
    }
    if name.eq_ignore_ascii_case("create") {
        return Err(PromptSkillError::ReservedName);
    }
    Ok(())
}

impl PromptSkills {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0
            .iter()
            .map(|(name, text)| (name.as_str(), text.as_str()))
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(&name.to_ascii_lowercase()).map(String::as_str)
    }

    /// Saves a new skill or replaces an existing skill using its original name and text.
    ///
    /// # Errors
    /// Returns an error for an invalid name, empty text, a duplicate, or a stale edit.
    pub fn save(
        &mut self,
        name: &str,
        text: String,
        original: Option<(&str, &str)>,
    ) -> Result<(), PromptSkillError> {
        let name = name.trim();
        validate_name(name)?;
        if text.trim().is_empty() {
            return Err(PromptSkillError::EmptyText);
        }
        let name = name.to_ascii_lowercase();
        if original.is_none_or(|(old_name, _)| old_name != name) && self.0.contains_key(&name) {
            return Err(PromptSkillError::DuplicateName);
        }
        if let Some((old_name, old_text)) = original {
            self.remove(old_name, old_text)?;
        }
        self.0.insert(name, text);
        Ok(())
    }

    /// # Errors
    /// Returns an error if the original skill was changed or removed.
    pub fn remove(&mut self, name: &str, original_text: &str) -> Result<(), PromptSkillError> {
        if self.0.get(name).map(String::as_str) != Some(original_text) {
            return Err(PromptSkillError::Changed);
        }
        self.0.remove(name);
        Ok(())
    }
}

/// A local command that acts on the draft without submitting a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptSkillCommand<'a> {
    Create(&'a str),
    Insert(&'a str),
}

impl<'a> PromptSkillCommand<'a> {
    /// Reads a command on the last non-blank line and returns its UTF-8 byte range.
    ///
    /// # Errors
    /// Returns an error if a line beginning with the `/skill` command has invalid arguments.
    pub fn parse(draft: &'a str) -> Result<Option<(Range<usize>, Self)>, PromptSkillError> {
        let end = draft.trim_end();
        let line = end.rsplit('\n').next().unwrap_or_default().trim_start();
        let mut words = line.split_whitespace();
        if words.next() != Some("/skill") {
            return Ok(None);
        }
        let first = words.next().ok_or(PromptSkillError::InvalidCommand)?;
        let command = if first.eq_ignore_ascii_case("create") {
            Self::Create(words.next().ok_or(PromptSkillError::InvalidCommand)?)
        } else {
            Self::Insert(first)
        };
        if words.next().is_some() {
            return Err(PromptSkillError::InvalidCommand);
        }
        let (Self::Create(name) | Self::Insert(name)) = command;
        validate_name(name)?;
        Ok(Some((end.len() - line.len()..end.len(), command)))
    }
}

#[cfg(test)]
mod tests {
    use super::{PromptSkillCommand as Command, PromptSkillError as Error, PromptSkills};
    use crate::AppConfig;

    #[test]
    fn command_range_covers_only_the_invocation_in_a_multiline_draft() {
        let prefix = "Änderung prüfen\n  ";
        let invocation = "/skill review";
        let draft = format!("{prefix}{invocation}   \n");
        assert_eq!(
            Command::parse(&draft),
            Ok(Some((
                prefix.len()..prefix.len() + invocation.len(),
                Command::Insert("review")
            )))
        );
        assert_eq!(
            Command::parse("/skill create My-Review"),
            Ok(Some((0..23, Command::Create("My-Review"))))
        );
    }

    #[test]
    fn command_parser_leaves_normal_chat_text_alone() {
        for draft in ["Use /skill review", "/skills", "/skill review\nSome text"] {
            assert_eq!(Command::parse(draft), Ok(None));
        }
        assert_eq!(Command::parse("/skill create"), Err(Error::InvalidCommand));
        assert_eq!(
            Command::parse("/skill review code"),
            Err(Error::InvalidCommand)
        );
        assert_eq!(Command::parse("/skill re.view"), Err(Error::InvalidName));
    }

    #[test]
    fn saves_exact_text_and_rejects_conflicts_without_losing_skills() -> Result<(), Error> {
        let mut skills = PromptSkills::default();
        let text = "  Review this change.\n\nList findings.\n";
        skills.save(" Review ", text.into(), None)?;
        assert_eq!(skills.get("REVIEW"), Some(text));
        assert_eq!(
            skills.save("REVIEW", "Other text".into(), None),
            Err(Error::DuplicateName)
        );
        assert_eq!(
            skills.save("create", "Text".into(), None),
            Err(Error::ReservedName)
        );
        assert_eq!(
            skills.save("empty", " \n".into(), None),
            Err(Error::EmptyText)
        );
        assert_eq!(
            skills.save("renamed", "Other text".into(), Some(("review", "stale"))),
            Err(Error::Changed)
        );
        skills.save("renamed", text.into(), Some(("review", text)))?;
        assert_eq!(skills.get("review"), None);
        assert_eq!(skills.remove("renamed", "stale"), Err(Error::Changed));
        skills.remove("renamed", text)?;
        assert!(skills.is_empty());
        Ok(())
    }

    #[test]
    fn config_defaults_and_persists_skills() -> Result<(), Box<dyn std::error::Error>> {
        let mut config: AppConfig = toml::from_str("")?;
        assert!(config.prompt_skills.is_empty());
        config
            .prompt_skills
            .save("review", "Details\n\n- Review code\n".into(), None)?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.toml");
        config.save_to(&path)?;
        assert_eq!(AppConfig::load(&path)?.prompt_skills, config.prompt_skills);
        Ok(())
    }
}
