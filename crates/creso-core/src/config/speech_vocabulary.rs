//! Names and terms Local Whisper should expect when dictating (`speech_vocabulary`).

use super::AppConfig;

/// More terms than this would not fit into Whisper's prompt anyway.
const MAX_TERMS: usize = 100;

/// Trims each term, joins inner whitespace and control characters to single
/// spaces, and drops empty terms and repeats (case-insensitively, keeping the
/// first). Terms may hold spaces ("Pull Request"); commas separate them.
pub(super) fn normalize<S: AsRef<str>>(terms: &[S]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for term in terms.iter().flat_map(|term| term.as_ref().split(',')) {
        let term = term
            .split(|c: char| c.is_whitespace() || c.is_control())
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if !term.is_empty() && !out.iter().any(|known| known.eq_ignore_ascii_case(&term)) {
            out.push(term);
        }
        if out.len() == MAX_TERMS {
            break;
        }
    }
    out
}

impl AppConfig {
    /// Parses the comma-separated dictation vocabulary typed in Settings.
    #[must_use]
    pub fn parse_speech_vocabulary(raw: &str) -> Vec<String> {
        normalize(&[raw])
    }

    /// The dictation vocabulary as a comma-separated string for the Settings field.
    #[must_use]
    pub fn format_speech_vocabulary(&self) -> String {
        self.speech_vocabulary.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::{AppConfig, MAX_TERMS};

    #[test]
    fn parses_terms_with_spaces_and_drops_repeats() {
        assert_eq!(
            AppConfig::parse_speech_vocabulary(" Tauri,  Pull \0 Request ,,tauri, Hyprland "),
            vec!["Tauri", "Pull Request", "Hyprland"]
        );
        assert_eq!(
            AppConfig::parse_speech_vocabulary(" , "),
            Vec::<String>::new()
        );
    }

    #[test]
    fn keeps_at_most_the_first_hundred_terms() {
        let raw: Vec<String> = (0..150).map(|i| format!("t{i}")).collect();
        let parsed = AppConfig::parse_speech_vocabulary(&raw.join(","));
        assert_eq!(parsed.len(), MAX_TERMS);
        assert_eq!(parsed.first().map(String::as_str), Some("t0"));
    }

    #[test]
    fn loading_cleans_up_a_hand_edited_list() {
        let mut config = AppConfig {
            speech_vocabulary: vec![String::from(" a , b"), String::from("A")],
            ..AppConfig::default()
        };
        config.clamp_values();
        assert_eq!(config.speech_vocabulary, vec!["a", "b"]);
        assert_eq!(config.format_speech_vocabulary(), "a, b");
    }
}
