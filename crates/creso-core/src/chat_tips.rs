//! Tips in new agent chats: one prompt a day that shows something CresoEdit can do. Every tip
//! is shown once, and only while the features it needs are turned on.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{AppConfig, LanguageId, language::ALL_LANGUAGES};

/// Which tips were shown (`[chat_tips]` in `config.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatTipsProgress {
    /// Local day the last tip was shown (`2026-12-23`), empty before the first one.
    pub last_day: String,
    /// Ids of the tips shown so far.
    pub seen: Vec<String>,
}

impl ChatTipsProgress {
    /// Whether no tip was shown yet.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// What the choice of a tip depends on besides the settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TipContext {
    /// The project's main language when its extension is not installed.
    pub missing_language: Option<&'static str>,
    /// Another agent this chat can hand a review to.
    pub reviewer: Option<&'static str>,
}

/// The tips, in the order they are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tip {
    Theme,
    Language,
    Routine,
    Review,
    Shortcuts,
    Snippet,
    Skill,
    Extension,
}

const TIPS: &[Tip] = &[
    Tip::Theme,
    Tip::Language,
    Tip::Routine,
    Tip::Review,
    Tip::Shortcuts,
    Tip::Snippet,
    Tip::Skill,
    Tip::Extension,
];

impl Tip {
    /// The id stored in [`ChatTipsProgress::seen`]; never change one.
    const fn id(self) -> &'static str {
        match self {
            Self::Theme => "theme",
            Self::Language => "language",
            Self::Routine => "routine",
            Self::Review => "review",
            Self::Shortcuts => "shortcuts",
            Self::Snippet => "snippet",
            Self::Skill => "skill",
            Self::Extension => "extension",
        }
    }

    /// The prompt, or `None` while something it needs is turned off or does not apply.
    fn prompt(self, config: &AppConfig, context: &TipContext) -> Option<String> {
        let docs = config.cresoedit_mcp_server;
        let propose = docs && config.agent_setup_changes;
        let fixed = |usable: bool, prompt: &str| usable.then(|| prompt.to_owned());
        match self {
            Self::Theme => fixed(
                docs,
                "Create a CresoEdit theme that looks like a rainy night in Tokyo",
            ),
            Self::Language => context
                .missing_language
                .filter(|_| propose)
                .map(|language| format!("Set up CresoEdit for {language}")),
            Self::Routine => fixed(
                propose && config.routines_enabled,
                "Create a routine that reviews yesterday's commits every morning",
            ),
            Self::Review => context
                .reviewer
                .filter(|_| config.agent_delegation.is_active())
                .map(|agent| format!("Ask {agent} to review my uncommitted changes")),
            Self::Shortcuts => fixed(docs, "Which CresoEdit shortcuts should I know?"),
            Self::Snippet => fixed(
                propose && config.snippets,
                "Add a CresoEdit snippet for a unit test in this project's style",
            ),
            Self::Skill => fixed(
                propose,
                "Create a chat skill for how we write commit messages",
            ),
            Self::Extension => fixed(
                docs,
                "Build a small CresoEdit extension that highlights TODO comments",
            ),
        }
    }
}

impl AppConfig {
    /// Whether a new chat on `today` may still show a tip. Cheap: check it before gathering a
    /// [`TipContext`].
    #[must_use]
    pub fn chat_tip_due(&self, today: &str) -> bool {
        self.agent_chat_tips
            && self.chat_tips.last_day != today
            && TIPS.iter().any(|tip| !self.chat_tip_seen(*tip))
    }

    /// Takes the next tip for a chat opened on `today` and remembers it as shown. `None` when
    /// tips are off, today's tip was shown, or no remaining tip fits.
    pub fn take_chat_tip(&mut self, today: &str, context: &TipContext) -> Option<String> {
        if !self.chat_tip_due(today) {
            return None;
        }
        let (tip, prompt) = TIPS
            .iter()
            .filter(|tip| !self.chat_tip_seen(**tip))
            .find_map(|tip| Some((*tip, tip.prompt(self, context)?)))?;
        today.clone_into(&mut self.chat_tips.last_day);
        self.chat_tips.seen.push(tip.id().to_owned());
        Some(prompt)
    }

    fn chat_tip_seen(&self, tip: Tip) -> bool {
        self.chat_tips.seen.iter().any(|seen| seen == tip.id())
    }
}

/// The programming language most of the project's files are written in. Data and text formats
/// such as JSON and Markdown do not count.
#[must_use]
pub fn main_language(files: impl IntoIterator<Item = LanguageId>) -> Option<LanguageId> {
    let mut counts: HashMap<LanguageId, usize> = HashMap::new();
    for language in files {
        if !matches!(
            language,
            LanguageId::Json
                | LanguageId::Toml
                | LanguageId::Yaml
                | LanguageId::Markdown
                | LanguageId::Xml
                | LanguageId::Xliff
                | LanguageId::PlainText
        ) {
            *counts.entry(language).or_default() += 1;
        }
    }
    // In list order and reversed, so a tie always goes to the first listed language.
    ALL_LANGUAGES
        .iter()
        .rev()
        .filter_map(|language| Some((*language, *counts.get(language)?)))
        .max_by_key(|(_, count)| *count)
        .map(|(language, _)| language)
}

#[cfg(test)]
mod tests;
