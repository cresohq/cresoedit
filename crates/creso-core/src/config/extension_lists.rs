//! File extension lists in the configuration (soft wrap, color picker).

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
