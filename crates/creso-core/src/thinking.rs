//! A chosen thinking level (reasoning effort) as the settings store it.

use serde::{Deserialize, Serialize};

/// Longest option id or value.
const MAX_LEN: usize = 64;

/// A chosen thinking level: the provider's config option and its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThinkingLevel {
    /// Config option id the provider reported (e.g. `reasoning_effort`).
    pub option: String,
    /// Value of that option (e.g. `high`).
    pub value: String,
}

impl ThinkingLevel {
    /// Without surrounding spaces, or `None` when a part is empty or unreasonably long.
    #[must_use]
    pub fn sanitized(&self) -> Option<Self> {
        let clean = |text: &str| {
            let text = text.trim();
            (!text.is_empty() && text.len() <= MAX_LEN).then(|| text.to_owned())
        };
        Some(Self {
            option: clean(&self.option)?,
            value: clean(&self.value)?,
        })
    }

    /// The value with a capital first letter, for a level whose label is not known.
    #[must_use]
    pub fn label(&self) -> String {
        let mut chars = self.value.chars();
        chars.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(chars).collect()
        })
    }
}
