//! File extension lists in the configuration (soft wrap, color picker).

impl super::AppConfig {
    /// Parses a comma-, semicolon-, or whitespace-separated list of file extensions into a
    /// normalized, deduplicated list without leading dots.
    pub fn parse_extension_list(raw: &str) -> Vec<String> {
        let tokens: Vec<String> = raw
            .split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace())
            .map(ToOwned::to_owned)
            .collect();
        normalize_extension_list(&tokens)
    }

    /// Formats `soft_wrap_extensions` as a clean comma-separated string for settings display.
    pub fn format_soft_wrap_extensions(&self) -> String {
        self.soft_wrap_extensions.join(", ")
    }

    /// Formats `color_picker_extensions` as a clean comma-separated string for settings display.
    #[must_use]
    pub fn format_color_picker_extensions(&self) -> String {
        self.color_picker_extensions.join(", ")
    }
}

/// Default file extensions that keep soft wrap enabled when global soft wrap is off.
pub(super) fn default_soft_wrap_extensions() -> Vec<String> {
    vec![String::from("md"), String::from("txt")]
}

pub(super) fn normalize_single_extension(raw: &str) -> String {
    raw.trim().trim_start_matches('.').to_ascii_lowercase()
}

pub(super) fn normalize_extension_list(entries: &[String]) -> Vec<String> {
    let mut normalized = Vec::with_capacity(entries.len());
    for entry in entries {
        let cleaned = normalize_single_extension(entry);
        if !cleaned.is_empty() && !normalized.contains(&cleaned) {
            normalized.push(cleaned);
        }
    }
    normalized
}
