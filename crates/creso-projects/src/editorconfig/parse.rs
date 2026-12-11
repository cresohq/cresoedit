//! `.editorconfig` file parser.

use super::glob::Glob;

/// Longest section name read, in characters (the limit of the EditorConfig reference
/// implementation). Longer sections and their properties are skipped, which also bounds the
/// glob parser's work on untrusted files.
const MAX_SECTION_NAME_CHARS: usize = 4096;

/// One `[glob]` section with its `key = value` pairs in file order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Section {
    pub(super) glob: Glob,
    /// Lowercase keys and lowercase values (all supported properties are case-insensitive).
    pub(super) properties: Vec<(String, String)>,
}

/// A parsed `.editorconfig` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorConfigFile {
    /// `root = true` in the preamble: stop searching parent directories.
    pub root: bool,
    pub(super) sections: Vec<Section>,
}

impl EditorConfigFile {
    /// Parses `.editorconfig` text. Unknown keys are kept; malformed lines are skipped.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut file = Self::default();
        // Inside a section whose name was too long: its properties belong to nothing.
        let mut skipping = false;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                skipping = name.chars().nth(MAX_SECTION_NAME_CHARS).is_some();
                if skipping {
                    tracing::warn!("EditorConfig section name too long; section skipped");
                    continue;
                }
                file.sections.push(Section {
                    glob: Glob::new(name),
                    properties: Vec::new(),
                });
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim().to_ascii_lowercase();
            if key.is_empty() || skipping {
                continue;
            }
            match file.sections.last_mut() {
                Some(section) => section.properties.push((key, value)),
                None if key == "root" => file.root = value == "true",
                None => {}
            }
        }
        file
    }

    /// Number of `[glob]` sections.
    #[must_use]
    pub const fn section_count(&self) -> usize {
        self.sections.len()
    }
}

#[cfg(test)]
mod tests {
    use super::EditorConfigFile;

    #[test]
    fn parses_root_sections_and_comments() {
        let file = EditorConfigFile::parse(
            "\u{feff}# comment\nroot = TRUE\n\n[*]\nindent_style = Space\n; note\n[*.md]\ntrim_trailing_whitespace=false\n",
        );
        assert!(file.root);
        assert_eq!(file.section_count(), 2);
        let first = file.sections.first().map(|s| s.properties.clone());
        assert_eq!(
            first,
            Some(vec![("indent_style".to_owned(), "space".to_owned())])
        );
        assert!(file.sections.get(1).is_some_and(|s| s.glob.matches("a.md")));
    }

    #[test]
    fn root_only_counts_in_the_preamble_and_bad_lines_are_skipped() {
        let file = EditorConfigFile::parse("garbage\n= nokey\n[*]\nroot = true\n");
        assert!(!file.root);
        assert_eq!(file.sections.first().map(|s| s.properties.len()), Some(1));
    }

    #[test]
    fn sections_with_overlong_names_are_skipped_with_their_properties() {
        let long = "a".repeat(super::MAX_SECTION_NAME_CHARS + 1);
        let fits = "b".repeat(super::MAX_SECTION_NAME_CHARS);
        let text = format!("[*]\nindent_size = 2\n[{long}]\nindent_size = 8\n[{fits}]\nx = y\n");
        let file = EditorConfigFile::parse(&text);
        assert_eq!(file.section_count(), 2);
        assert_eq!(file.sections.first().map(|s| s.properties.len()), Some(1));
        assert!(file.sections.get(1).is_some_and(|s| s.glob.matches(&fits)));
    }

    #[test]
    fn empty_input_is_an_empty_non_root_file() {
        assert_eq!(EditorConfigFile::parse(""), EditorConfigFile::default());
    }
}
