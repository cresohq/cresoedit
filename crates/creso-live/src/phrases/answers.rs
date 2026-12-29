//! How a yes or no is asked for and which words count as one, for every language in which
//! somebody who speaks it well has checked the words.
//!
//! A misunderstood word can allow something, so a new list needs such a check first.

/// Everything about answering a request by voice in one language.
#[derive(Debug)]
pub(crate) struct SpokenAnswers {
    /// Ends the question.
    pub(super) question: &'static str,
    /// Begins the question about a command, from the names of the chat and its project.
    pub(super) wants_command: fn(&str, &str) -> String,
    /// Said after an answer that was neither a yes nor a no.
    pub(crate) yes_or_no: &'static str,
    pub(crate) allowed: &'static str,
    pub(crate) rejected: &'static str,
    /// Said when the request changed meanwhile.
    pub(crate) too_late: &'static str,
    pub(crate) yes: &'static [&'static str],
    /// Agree only without a no next to them: "mach das" but not "mach das nicht".
    pub(crate) agree: &'static [&'static str],
    pub(crate) no: &'static [&'static str],
    /// Say nothing on their own.
    pub(crate) fillers: &'static [&'static str],
}

/// With the English words that are common in spoken German.
pub(super) const GERMAN: SpokenAnswers = SpokenAnswers {
    question: "Ist das okay?",
    wants_command: |chat, project| {
        format!("Der Chat {chat} in {project} möchte diesen Befehl ausführen:")
    },
    yes_or_no: "Sag bitte ja oder nein.",
    allowed: "Okay, erlaubt.",
    rejected: "Okay, abgelehnt.",
    too_late: "Das ging nicht mehr. Schau bitte auf dein Handy.",
    yes: &["ja", "jo", "jep", "jawohl", "yes", "yeah", "yep", "yup"],
    agree: &[
        "ok",
        "okay",
        "klar",
        "mach",
        "machen",
        "tu",
        "erlaube",
        "erlauben",
        "erlaubt",
        "genehmige",
        "genehmigt",
        "genehmigen",
        "einverstanden",
    ],
    no: &[
        "nein",
        "nee",
        "nö",
        "ne",
        "nicht",
        "no",
        "nope",
        "stop",
        "stopp",
        "ablehnen",
        "abgelehnt",
    ],
    fillers: &[
        "bitte", "das", "es", "ruhig", "gerne", "gern", "danke", "lieber", "auf", "keinen", "fall",
    ],
};

pub(super) const ENGLISH: SpokenAnswers = SpokenAnswers {
    question: "Is that okay?",
    wants_command: |chat, project| {
        format!("The chat {chat} in {project} wants to run this command:")
    },
    yes_or_no: "Please say yes or no.",
    allowed: "Okay, allowed.",
    rejected: "Okay, rejected.",
    too_late: "That did not work any more. Please look at your phone.",
    yes: &["yes", "yeah", "yep", "yup", "sure"],
    agree: &["ok", "okay", "do", "allow", "approve", "approved", "go"],
    no: &[
        "no", "nope", "not", "don't", "dont", "stop", "deny", "denied", "reject",
    ],
    fillers: &["please", "it", "that", "ahead", "thanks"],
};
