//! File extension lists in the configuration (soft wrap, color picker).

use std::path::Path;

use crate::LanguageId;

impl super::AppConfig {
    /// Returns whether soft wrap should be enabled for a document with the given `path` and
    /// `language`, accounting for both the global `soft_wrap` toggle and per-extension exceptions.
    pub fn effective_soft_wrap(&self, path: Option<&Path>, language: LanguageId) -> bool {
        if self.soft_wrap {
            return true;
        }
        if let Some(ext) = path
            .and_then(Path::extension)
            .and_then(|os| os.to_str())
            .map(str::to_ascii_lowercase)
            && self
                .soft_wrap_extensions
                .iter()
                .any(|configured| normalize_single_extension(configured) == ext)
        {
            return true;
        }
        if path.is_none() && language == LanguageId::Markdown {
            return self.soft_wrap_extensions.iter().any(|configured| {
                let norm = normalize_single_extension(configured);
                norm == "md" || norm == "markdown"
            });
        }
        false
    }

    /// Returns whether inline color previews and the color picker are allowed for `path`.
    ///
    /// When `color_picker_extensions` is empty, all files are allowed. Otherwise only files whose
    /// extension matches one of the configured entries are enabled.
    #[must_use]
    pub fn color_picker_enabled_for_path(&self, path: Option<&Path>) -> bool {
        if self.color_picker_extensions.is_empty() {
            return true;
        }
        let Some(ext) = path
            .and_then(Path::extension)
            .and_then(|os| os.to_str())
            .map(str::to_ascii_lowercase)
        else {
            return false;
        };
        self.color_picker_extensions
            .iter()
            .any(|configured| normalize_single_extension(configured) == ext)
    }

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
