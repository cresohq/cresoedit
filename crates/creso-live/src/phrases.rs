//! What CresoEdit itself says in a call, in the user's language.
//!
//! These are spoken, not shown in the interface, so they live here and not with the interface
//! texts.

use creso_remote::{LiveAnswer, LiveRequest};

/// Language of the sentences CresoEdit says itself. The agent answers in any language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Language {
    German,
    English,
}

impl Language {
    /// Reads a language tag such as `de-DE`. Everything but German gets English.
    pub(crate) fn from_tag(tag: &str) -> Self {
        let primary = tag.split(['-', '_']).next().unwrap_or_default();
        if primary.eq_ignore_ascii_case("de") {
            Self::German
        } else {
            Self::English
        }
    }

    const fn pick(self, german: &'static str, english: &'static str) -> &'static str {
        match self {
            Self::German => german,
            Self::English => english,
        }
    }

    pub(crate) const fn greeting(self) -> &'static str {
        self.pick("Hallo, ich höre.", "Hello, I'm listening.")
    }

    /// Said when the agent takes long, the first time and later.
    pub(crate) const fn still_working(self, again: bool) -> &'static str {
        if again {
            self.pick("Ich bin noch dran.", "I'm still on it.")
        } else {
            self.pick("Einen Moment.", "One moment.")
        }
    }

    pub(crate) const fn code(self) -> &'static str {
        self.pick("Den Code siehst du im Text.", "The code is in the text.")
    }

    pub(crate) const fn table(self) -> &'static str {
        self.pick(
            "Die Tabelle siehst du im Text.",
            "The table is in the text.",
        )
    }

    pub(crate) const fn agent_failed(self) -> &'static str {
        self.pick(
            "Da ist etwas schiefgegangen. Die Meldung steht im Text.",
            "Something went wrong. The message is in the text.",
        )
    }

    /// Its name for the agent and the voice.
    pub(crate) const fn name(self) -> &'static str {
        self.pick("German", "English")
    }

    pub(crate) const fn answered(self, accepted: bool) -> &'static str {
        if accepted {
            self.pick("Okay, erlaubt.", "Okay, allowed.")
        } else {
            self.pick("Okay, abgelehnt.", "Okay, rejected.")
        }
    }

    pub(crate) const fn not_answered(self) -> &'static str {
        self.pick(
            "Das ging nicht mehr. Schau bitte auf dein Handy.",
            "That did not work any more. Please look at your phone.",
        )
    }

    pub(crate) const fn yes_or_no(self) -> &'static str {
        self.pick("Sag bitte ja oder nein.", "Please say yes or no.")
    }

    /// Said when the agent ended its turn without an answer.
    pub(crate) const fn no_answer(self) -> &'static str {
        self.pick(
            "Darauf habe ich keine Antwort bekommen. Frag mich bitte noch einmal.",
            "I did not get an answer to that. Please ask me again.",
        )
    }

    /// The question about a waiting request, or why it cannot be answered by voice, in parts
    /// that are spoken one by one.
    pub(crate) fn request(self, request: &LiveRequest) -> Vec<String> {
        let LiveRequest { chat, project, .. } = request;
        let title = request.title.trim().trim_end_matches(['.', ':']);
        let detail = request.detail.trim();
        let by_voice = request.answer == LiveAnswer::Voice;
        // Everything a yes would allow is read out. The rest is for reading on the screen.
        let what = if !by_voice || detail.is_empty() || detail == title {
            vec![format!("{title}.")]
        } else if request.command {
            vec![format!("{detail}.")]
        } else {
            vec![format!("{title}:"), format!("{detail}.")]
        };
        let end = match request.answer {
            LiveAnswer::Voice => self.pick("Ist das okay?", "Is that okay?"),
            LiveAnswer::Tap => self.pick(
                "Dafür musst du auf dem Handy tippen.",
                "You need to tap on the phone for that.",
            ),
            LiveAnswer::Computer => self.pick(
                "Das kannst du nur am Computer beantworten.",
                "You can only answer that on the computer.",
            ),
        };
        let wants = if request.plan {
            self.pick("hat einen Plan", "has a plan")
        } else if request.command && by_voice {
            self.pick(
                "möchte diesen Befehl ausführen",
                "wants to run this command",
            )
        } else {
            self.pick("möchte etwas tun", "wants to do something")
        };
        let the_chat = self.pick("Der Chat", "The chat");
        let mut parts = vec![format!("{the_chat} {chat} in {project} {wants}:")];
        parts.extend(what);
        parts.push(end.to_owned());
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::Language;

    #[test]
    fn only_german_tags_are_german() {
        for tag in ["de", "de-DE", "de_AT", "DE"] {
            assert_eq!(Language::from_tag(tag), Language::German, "{tag}");
        }
        for tag in ["en-US", "", "den", "fr-FR"] {
            assert_eq!(Language::from_tag(tag), Language::English, "{tag}");
        }
    }
}
