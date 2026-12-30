//! What CresoEdit itself says in a call, in the user's language.
//!
//! These are spoken, not shown in the interface, so they live here and not with the interface
//! texts.

mod answers;
#[cfg(test)]
mod tests;
mod texts;

use creso_remote::{LiveAnswer, LiveRequest};

use crate::chat::Activity;
pub(crate) use answers::SpokenAnswers;
pub(crate) use texts::Phrases;

/// The languages the voice speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Language {
    German,
    English,
    French,
    Spanish,
    Italian,
    Portuguese,
    Russian,
    Chinese,
    Japanese,
    Korean,
}

impl Language {
    pub(crate) const ALL: [Self; 10] = [
        Self::German,
        Self::English,
        Self::French,
        Self::Spanish,
        Self::Italian,
        Self::Portuguese,
        Self::Russian,
        Self::Chinese,
        Self::Japanese,
        Self::Korean,
    ];

    /// The language of a tag such as `de-DE`, if the voice speaks it.
    pub(crate) fn known(tag: &str) -> Option<Self> {
        let primary = tag.split(['-', '_']).next().unwrap_or_default();
        Self::ALL
            .into_iter()
            .find(|language| primary.eq_ignore_ascii_case(language.code()))
    }

    /// Reads a language tag. A language the voice does not speak gets English.
    pub(crate) fn from_tag(tag: &str) -> Self {
        Self::known(tag).unwrap_or(Self::English)
    }

    /// Its code in language tags, which Whisper uses as well.
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::German => "de",
            Self::English => "en",
            Self::French => "fr",
            Self::Spanish => "es",
            Self::Italian => "it",
            Self::Portuguese => "pt",
            Self::Russian => "ru",
            Self::Chinese => "zh",
            Self::Japanese => "ja",
            Self::Korean => "ko",
        }
    }

    /// Its name for the agent and the voice.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::German => "German",
            Self::English => "English",
            Self::French => "French",
            Self::Spanish => "Spanish",
            Self::Italian => "Italian",
            Self::Portuguese => "Portuguese",
            Self::Russian => "Russian",
            Self::Chinese => "Chinese",
            Self::Japanese => "Japanese",
            Self::Korean => "Korean",
        }
    }

    pub(crate) const fn phrases(self) -> &'static Phrases {
        match self {
            Self::German => &texts::GERMAN,
            Self::English => &texts::ENGLISH,
            Self::French => &texts::FRENCH,
            Self::Spanish => &texts::SPANISH,
            Self::Italian => &texts::ITALIAN,
            Self::Portuguese => &texts::PORTUGUESE,
            Self::Russian => &texts::RUSSIAN,
            Self::Chinese => &texts::CHINESE,
            Self::Japanese => &texts::JAPANESE,
            Self::Korean => &texts::KOREAN,
        }
    }

    /// How a spoken yes or no is asked for and understood. `None` as long as nobody who speaks
    /// the language well has checked its words: requests then need a tap.
    pub(crate) const fn spoken_answers(self) -> Option<&'static SpokenAnswers> {
        match self {
            Self::German => Some(&answers::GERMAN),
            Self::English => Some(&answers::ENGLISH),
            Self::French
            | Self::Spanish
            | Self::Italian
            | Self::Portuguese
            | Self::Russian
            | Self::Chinese
            | Self::Japanese
            | Self::Korean => None,
        }
    }

    /// Said when the agent works for long, with what it does.
    pub(crate) const fn still_working(self, activity: Activity) -> &'static str {
        let phrases = self.phrases();
        match activity {
            Activity::Reading => phrases.reading,
            Activity::Editing => phrases.editing,
            Activity::Running => phrases.running,
            Activity::Other => phrases.still_working,
        }
    }

    /// The question about a waiting request, or why it cannot be answered by voice, in parts
    /// that are spoken one by one.
    pub(crate) fn request(self, request: &LiveRequest) -> Vec<String> {
        let phrases = self.phrases();
        let title = request.title.trim().trim_end_matches(['.', ':']);
        let detail = request.detail.trim();
        let by_voice = self
            .spoken_answers()
            .filter(|_| request.answer == LiveAnswer::Voice);
        let title_says_all = detail.is_empty() || detail == title;
        // Everything a yes would allow is read out. The rest is for reading on the screen.
        let what = if by_voice.is_none() || title_says_all {
            vec![format!("{title}.")]
        } else if request.command {
            vec![format!("{detail}.")]
        } else {
            vec![format!("{title}:"), format!("{detail}.")]
        };
        let end = match (by_voice, request.answer) {
            (Some(answers), _) => answers.question,
            (None, LiveAnswer::Computer) => phrases.needs_computer,
            (None, LiveAnswer::Voice | LiveAnswer::Tap) => phrases.needs_tap,
        };
        let wants = match by_voice {
            _ if request.plan => phrases.has_plan,
            Some(answers) if request.command => answers.wants_command,
            _ => phrases.wants_something,
        };
        let mut parts = vec![wants.to_owned()];
        parts.extend(what);
        parts.push(end.to_owned());
        parts
    }
}
