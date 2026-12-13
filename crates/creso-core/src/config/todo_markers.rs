//! The words the TODO Explorer looks for (`todo_markers`).

use super::AppConfig;

/// Markers found when the setting is empty.
pub const DEFAULT_TODO_MARKERS: [&str; 3] = ["TODO", "FIXME", "HACK"];

pub(super) fn defaults() -> Vec<String> {
    DEFAULT_TODO_MARKERS.map(str::to_owned).to_vec()
}

/// Trims `markers`, drops empty ones and repeats (keeping the first), and falls back to
/// [`DEFAULT_TODO_MARKERS`] when nothing is left. A marker is one word: whitespace splits it.
pub(super) fn normalize<S: AsRef<str>>(markers: &[S]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in markers
        .iter()
        .flat_map(|marker| {
            marker
                .as_ref()
                .split(|c: char| c == ',' || c.is_whitespace())
        })
        .filter(|word| !word.is_empty())
    {
        if !out.iter().any(|known| known == word) {
            out.push(word.to_owned());
        }
    }
    if out.is_empty() { defaults() } else { out }
}

impl AppConfig {
    /// Parses the comma-separated markers typed in Settings.
    #[must_use]
    pub fn parse_todo_markers(raw: &str) -> Vec<String> {
        normalize(&[raw])
    }

    /// The markers as a comma-separated string for the Settings field.
    #[must_use]
    pub fn format_todo_markers(&self) -> String {
        self.todo_markers.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::{AppConfig, DEFAULT_TODO_MARKERS};

    #[test]
    fn parses_trims_and_dedupes_markers() {
        assert_eq!(
            AppConfig::parse_todo_markers(" TODO, NOTE ,,TODO XXX "),
            vec!["TODO", "NOTE", "XXX"]
        );
    }

    #[test]
    fn empty_markers_fall_back_to_the_defaults() {
        assert_eq!(AppConfig::parse_todo_markers(" , "), DEFAULT_TODO_MARKERS);
        let mut config = AppConfig {
            todo_markers: Vec::new(),
            ..AppConfig::default()
        };
        config.clamp_values();
        assert_eq!(config.todo_markers, DEFAULT_TODO_MARKERS);
        assert_eq!(config.format_todo_markers(), "TODO, FIXME, HACK");
    }
}
