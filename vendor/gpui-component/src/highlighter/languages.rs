use gpui::SharedString;

use crate::highlighter::GrammarConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, enum_iterator::Sequence)]
pub enum Language {
    Json,
    Plain,
    #[cfg(test)]
    C,
    #[cfg(test)]
    CMake,
    #[cfg(test)]
    Css,
    #[cfg(test)]
    Html,
    #[cfg(test)]
    JavaScript,
    #[cfg(test)]
    Markdown,
    #[cfg(test)]
    MarkdownInline,
    #[cfg(test)]
    Php,
    #[cfg(test)]
    Python,
    #[cfg(test)]
    Rust,
    #[cfg(test)]
    Sql,
}

impl From<Language> for SharedString {
    fn from(language: Language) -> Self {
        language.name().into()
    }
}

impl Language {
    pub fn all() -> impl Iterator<Item = Self> {
        enum_iterator::all::<Language>()
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Plain => "text",
            #[cfg(test)]
            Self::C => "c",
            #[cfg(test)]
            Self::CMake => "cmake",
            #[cfg(test)]
            Self::Css => "css",
            #[cfg(test)]
            Self::Html => "html",
            #[cfg(test)]
            Self::JavaScript => "javascript",
            #[cfg(test)]
            Self::Markdown => "markdown",
            #[cfg(test)]
            Self::MarkdownInline => "markdown_inline",
            #[cfg(test)]
            Self::Php => "php",
            #[cfg(test)]
            Self::Python => "python",
            #[cfg(test)]
            Self::Rust => "rust",
            #[cfg(test)]
            Self::Sql => "sql",
        }
    }

    #[allow(unused)]
    pub fn from_str(s: &str) -> Self {
        Self::from_name(s).unwrap_or(Self::Plain)
    }

    pub(crate) fn from_name(s: &str) -> Option<Self> {
        match s {
            "text" | "plain" | "plaintext" => Some(Self::Plain),
            "json" | "jsonc" => Some(Self::Json),
            #[cfg(test)]
            "c" => Some(Self::C),
            #[cfg(test)]
            "cmake" => Some(Self::CMake),
            #[cfg(test)]
            "css" | "scss" => Some(Self::Css),
            #[cfg(test)]
            "html" => Some(Self::Html),
            #[cfg(test)]
            "javascript" | "js" => Some(Self::JavaScript),
            #[cfg(test)]
            "markdown" | "md" | "mdx" => Some(Self::Markdown),
            #[cfg(test)]
            "markdown_inline" | "markdown-inline" => Some(Self::MarkdownInline),
            #[cfg(test)]
            "php" | "php3" | "php4" | "php5" | "phtml" => Some(Self::Php),
            #[cfg(test)]
            "python" | "py" => Some(Self::Python),
            #[cfg(test)]
            "rust" | "rs" => Some(Self::Rust),
            #[cfg(test)]
            "sql" => Some(Self::Sql),
            _ => None,
        }
    }

    #[allow(unused)]
    pub(super) fn injection_languages(&self) -> Vec<SharedString> {
        let mut languages: Vec<&'static str> = Vec::new();

        match self {
            #[cfg(test)]
            Self::Markdown => {
                languages.push("markdown_inline");
                #[cfg(test)]
                languages.push("html");
            }
            #[cfg(test)]
            Self::Html => {
                #[cfg(test)]
                languages.push("javascript");
                #[cfg(test)]
                languages.push("css");
            }
            #[cfg(test)]
            Self::Rust => {
                languages.push("rust");
            }
            #[cfg(test)]
            Self::JavaScript => {
                languages.push("json");
                #[cfg(test)]
                languages.push("css");
                #[cfg(test)]
                languages.push("html");
                #[cfg(test)]
                languages.push("sql");
                languages.push("javascript");
            }
            #[cfg(test)]
            Self::Php => {
                languages.push("php");
                #[cfg(test)]
                languages.push("html");
                #[cfg(test)]
                languages.push("css");
                #[cfg(test)]
                languages.push("javascript");
                languages.push("json");
            }
            _ => {}
        }

        languages.into_iter().map(SharedString::from).collect()
    }

    /// Return the language info for the language.
    ///
    /// (language, query, injection, locals)
    pub(super) fn config(&self) -> GrammarConfig {
        let (language, query, injection, locals) = match self {
            Self::Plain => return GrammarConfig::plain(self.name()),
            Self::Json => (
                tree_sitter_json::LANGUAGE,
                include_str!("languages/json/highlights.scm"),
                "",
                "",
            ),
            #[cfg(test)]
            Self::Markdown => (
                tree_sitter_md::LANGUAGE,
                include_str!("languages/markdown/highlights.scm"),
                include_str!("languages/markdown/injections.scm"),
                "",
            ),
            #[cfg(test)]
            Self::MarkdownInline => (
                tree_sitter_md::INLINE_LANGUAGE,
                include_str!("languages/markdown_inline/highlights.scm"),
                "",
                "",
            ),
            #[cfg(test)]
            Self::Rust => (
                tree_sitter_rust::LANGUAGE,
                include_str!("languages/rust/highlights.scm"),
                include_str!("languages/rust/injections.scm"),
                "",
            ),
            #[cfg(test)]
            Self::C => (
                tree_sitter_c::LANGUAGE,
                tree_sitter_c::HIGHLIGHT_QUERY,
                "",
                "",
            ),
            #[cfg(test)]
            Self::JavaScript => (
                tree_sitter_javascript::LANGUAGE,
                include_str!("languages/javascript/highlights.scm"),
                include_str!("languages/javascript/injections.scm"),
                tree_sitter_javascript::LOCALS_QUERY,
            ),
            #[cfg(test)]
            Self::Python => (
                tree_sitter_python::LANGUAGE,
                tree_sitter_python::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
            #[cfg(test)]
            Self::Html => (
                tree_sitter_html::LANGUAGE,
                include_str!("languages/html/highlights.scm"),
                include_str!("languages/html/injections.scm"),
                "",
            ),
            #[cfg(test)]
            Self::Css => (
                tree_sitter_css::LANGUAGE,
                tree_sitter_css::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
            #[cfg(test)]
            Self::Sql => (
                tree_sitter_sequel::LANGUAGE,
                tree_sitter_sequel::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
            #[cfg(test)]
            Self::CMake => (
                tree_sitter_cmake::LANGUAGE,
                tree_sitter_cmake::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
            #[cfg(test)]
            Self::Php => (
                tree_sitter_php::LANGUAGE_PHP,
                tree_sitter_php::HIGHLIGHTS_QUERY,
                include_str!("languages/php/injections.scm"),
                "",
            ),
        };

        let language = tree_sitter::Language::new(language);

        GrammarConfig::new(
            self.name(),
            language,
            self.injection_languages(),
            query,
            injection,
            locals,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_language_name() {
        assert_eq!(Language::Plain.name(), "text");
        assert_eq!(Language::Json.name(), "json");

        assert_eq!(Language::MarkdownInline.name(), "markdown_inline");
        assert_eq!(Language::Markdown.name(), "markdown");

        assert_eq!(Language::Rust.name(), "rust");
        assert_eq!(Language::C.name(), "c");
        assert_eq!(Language::Sql.name(), "sql");
        assert_eq!(Language::JavaScript.name(), "javascript");
    }

    /// CMake used to be registered with empty highlights, so its files
    /// parsed but were never coloured.
    #[test]
    fn test_highlights_compile_for_cmake() {
        let config = Language::CMake.config();
        let grammar = config.language.expect("a grammar");
        let query = tree_sitter::Query::new(&grammar, &config.highlights)
            .unwrap_or_else(|err| panic!("cmake highlights don't compile: {err}"));
        assert!(query.pattern_count() > 0, "cmake has no highlights");
    }

    #[test]
    fn test_language_aliases_only_resolve_enabled_features() {
        assert_eq!(Language::from_name("text"), Some(Language::Plain));
        assert_eq!(Language::from_name("jsonc"), Some(Language::Json));
        assert_eq!(Language::from_name("unknown"), None);

        assert_eq!(Language::from_name("rs"), Some(Language::Rust));

        assert_eq!(Language::from_name("md"), Some(Language::Markdown));

        assert_eq!(Language::from_name("ts"), None);

        assert_eq!(Language::from_str("unknown"), Language::Plain);
    }

    #[test]
    fn test_every_language_query_compiles() {
        let failures: Vec<String> = Language::all()
            .filter_map(|language| {
                let config = language.config();
                let grammar = config.language?;
                let source = format!(
                    "{}{}{}",
                    config.injections, config.locals, config.highlights
                );
                let err = tree_sitter::Query::new(&grammar, &source).err()?;
                Some(format!("{}: {err}", language.name()))
            })
            .collect();
        assert!(failures.is_empty(), "{failures:#?}");
    }
}
