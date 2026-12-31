//! Per-language lexical rules that tell the bracket scanner where strings and comments are.
//!
//! These are deliberately small heuristics, not grammars: they only need to find the bytes a
//! bracket inside a string or a comment must not be counted in.

use crate::LanguageId;
use crate::language_addons::BracketStyle;

/// How one kind of quoted string behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct QuoteRule {
    /// The string may continue on the next line.
    pub(crate) multiline: bool,
    /// A backslash escapes the next byte.
    pub(crate) escapes: bool,
}

/// What a single quote (`'`) starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SingleQuote {
    /// A plain character.
    None,
    /// A string with the given rule.
    Str(QuoteRule),
    /// A Rust character literal when it looks like one (`'a'`, `'\n'`), else a lifetime.
    RustChar,
}

/// Lexical rules of one language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent lexical switches of a static per-language table"
)]
pub(crate) struct Rules {
    /// Markers that comment out the rest of the line.
    pub(crate) line_comments: &'static [&'static [u8]],
    /// A line comment only starts at the start of a line or after whitespace (`#` in shells,
    /// `//` in CSS where `url(http://…)` is common).
    pub(crate) comment_needs_space: bool,
    /// Block comment delimiters, checked before line comments.
    pub(crate) block: Option<(&'static [u8], &'static [u8])>,
    /// Block comments nest (`/* /* */ */`).
    pub(crate) nested_block: bool,
    pub(crate) double: Option<QuoteRule>,
    pub(crate) single: SingleQuote,
    pub(crate) backtick: Option<QuoteRule>,
    /// `"""` (and `'''` when single quotes are strings) start multi-line strings.
    pub(crate) triple: bool,
    /// Rust raw strings (`r"…"`, `r#"…"#`).
    pub(crate) rust_raw: bool,
    /// C# verbatim strings (`@"C:\temp\"`): multi-line, no backslash escapes.
    pub(crate) verbatim_at: bool,
    /// `#[` starts an attribute, not a comment (PHP 8).
    pub(crate) hash_attribute: bool,
}

const LINE: QuoteRule = QuoteRule {
    multiline: false,
    escapes: true,
};
const LINE_RAW: QuoteRule = QuoteRule {
    multiline: false,
    escapes: false,
};
const MULTI: QuoteRule = QuoteRule {
    multiline: true,
    escapes: true,
};
const MULTI_RAW: QuoteRule = QuoteRule {
    multiline: true,
    escapes: false,
};

const SLASH: &[&[u8]] = &[b"//"];
const HASH: &[&[u8]] = &[b"#"];
const DASH: &[&[u8]] = &[b"--"];
const C_BLOCK: Option<(&[u8], &[u8])> = Some((b"/*", b"*/"));

const NONE: Rules = Rules {
    line_comments: &[],
    comment_needs_space: false,
    block: None,
    nested_block: false,
    double: None,
    single: SingleQuote::None,
    backtick: None,
    triple: false,
    rust_raw: false,
    verbatim_at: false,
    hash_attribute: false,
};

const C_LIKE: Rules = Rules {
    line_comments: SLASH,
    block: C_BLOCK,
    double: Some(LINE),
    single: SingleQuote::Str(LINE),
    ..NONE
};

const RUST: Rules = Rules {
    nested_block: true,
    double: Some(MULTI),
    single: SingleQuote::RustChar,
    rust_raw: true,
    ..C_LIKE
};

const JAVASCRIPT: Rules = Rules {
    backtick: Some(MULTI),
    ..C_LIKE
};

const GO: Rules = Rules {
    backtick: Some(MULTI_RAW),
    ..C_LIKE
};

const JVM: Rules = Rules {
    triple: true,
    ..C_LIKE
};

const CSHARP: Rules = Rules {
    verbatim_at: true,
    ..JVM
};

const KOTLIN: Rules = Rules {
    nested_block: true,
    ..JVM
};

const SWIFT: Rules = Rules {
    single: SingleQuote::None,
    ..KOTLIN
};

const ZIG: Rules = Rules {
    block: None,
    ..C_LIKE
};

const BLOOD: Rules = Rules {
    rust_raw: true,
    block: None,
    ..JVM
};

const JSON: Rules = Rules {
    single: SingleQuote::None,
    ..C_LIKE
};

const PHP: Rules = Rules {
    line_comments: &[b"//", b"#"],
    double: Some(MULTI),
    single: SingleQuote::Str(MULTI),
    hash_attribute: true,
    ..C_LIKE
};

const CSS: Rules = Rules {
    comment_needs_space: true,
    ..C_LIKE
};

const HCL: Rules = Rules {
    line_comments: &[b"#", b"//"],
    single: SingleQuote::None,
    ..C_LIKE
};

const PYTHON: Rules = Rules {
    line_comments: HASH,
    double: Some(LINE),
    single: SingleQuote::Str(LINE),
    triple: true,
    ..NONE
};

const TOML: Rules = Rules {
    single: SingleQuote::Str(LINE_RAW),
    ..PYTHON
};

const YAML: Rules = Rules {
    line_comments: HASH,
    comment_needs_space: true,
    double: Some(LINE),
    single: SingleQuote::Str(LINE_RAW),
    ..NONE
};

const DOCKERFILE: Rules = Rules {
    single: SingleQuote::Str(LINE),
    ..YAML
};

const RUBY: Rules = Rules {
    line_comments: HASH,
    double: Some(MULTI),
    single: SingleQuote::Str(MULTI),
    ..NONE
};

const MAKE: Rules = Rules {
    line_comments: HASH,
    ..NONE
};

const CMAKE: Rules = Rules {
    line_comments: HASH,
    double: Some(MULTI),
    ..NONE
};

const SQL: Rules = Rules {
    line_comments: DASH,
    block: C_BLOCK,
    double: Some(MULTI_RAW),
    single: SingleQuote::Str(MULTI_RAW),
    backtick: Some(LINE_RAW),
    ..NONE
};

const LUA: Rules = Rules {
    line_comments: DASH,
    block: Some((b"--[[", b"]]")),
    double: Some(LINE),
    single: SingleQuote::Str(LINE),
    ..NONE
};

pub(crate) fn pack_rules(style: Option<BracketStyle>, comment: Option<&'static str>) -> Rules {
    let mut rules = match style {
        None => NONE,
        Some(BracketStyle::Simple) => ZIG,
        Some(BracketStyle::C) => C_LIKE,
        Some(BracketStyle::Javascript) => JAVASCRIPT,
        Some(BracketStyle::Python) => PYTHON,
        Some(BracketStyle::Rust) => RUST,
    };
    rules.line_comments = match comment {
        Some(token) => Box::leak(Box::new([token.as_bytes()])),
        None => &[],
    };
    rules
}

/// Rules for `language`, or `None` for prose and markup, where brackets are not code, and for
/// shell scripts, where `case` patterns end in an unpaired `)` that would skew every depth below.
pub(crate) const fn rules_for(language: LanguageId) -> Option<&'static Rules> {
    Some(match language {
        LanguageId::Rust => &RUST,
        LanguageId::TypeScript | LanguageId::Tsx | LanguageId::JavaScript | LanguageId::Jsx => {
            &JAVASCRIPT
        }
        LanguageId::Go => &GO,
        LanguageId::C | LanguageId::Cpp => &C_LIKE,
        LanguageId::CSharp => &CSHARP,
        LanguageId::Java => &JVM,
        LanguageId::Kotlin => &KOTLIN,
        LanguageId::Swift => &SWIFT,
        LanguageId::Zig => &ZIG,
        LanguageId::Blood => &BLOOD,
        LanguageId::Pack(pack) => &pack.rules,
        LanguageId::Json => &JSON,
        LanguageId::Php => &PHP,
        LanguageId::Css | LanguageId::Less | LanguageId::Scss => &CSS,
        LanguageId::Hcl => &HCL,
        LanguageId::Python => &PYTHON,
        LanguageId::Toml => &TOML,
        LanguageId::Yaml => &YAML,
        LanguageId::Dockerfile => &DOCKERFILE,
        LanguageId::Ruby => &RUBY,
        LanguageId::Make => &MAKE,
        LanguageId::Cmake => &CMAKE,
        LanguageId::Sql => &SQL,
        LanguageId::Lua => &LUA,
        LanguageId::Markdown
        | LanguageId::Html
        | LanguageId::Xml
        | LanguageId::Xliff
        | LanguageId::PlainText
        | LanguageId::Shell
        | LanguageId::Fish => return None,
    })
}

const SHELL: Rules = Rules {
    line_comments: HASH,
    comment_needs_space: true,
    double: Some(MULTI),
    single: SingleQuote::Str(MULTI_RAW),
    ..NONE
};

/// HTML and XML: only `<!-- -->` comments. Quotes in text content are not strings.
const MARKUP: Rules = Rules {
    block: Some((b"<!--", b"-->")),
    ..NONE
};

/// Files of an unknown language: the most common comment styles (`//`, `#`, `/* */`).
const GENERIC: Rules = Rules {
    line_comments: &[b"//", b"#"],
    comment_needs_space: true,
    block: C_BLOCK,
    double: Some(LINE),
    ..NONE
};

/// Rules that find the comments of `language`, or `None` for prose (Markdown, plain text)
/// where every line is text.
pub(crate) const fn comment_rules_for(language: LanguageId) -> Option<&'static Rules> {
    match language {
        LanguageId::Shell | LanguageId::Fish => Some(&SHELL),
        LanguageId::Html | LanguageId::Xml | LanguageId::Xliff => Some(&MARKUP),
        _ => rules_for(language),
    }
}

/// Rules for files whose language is not known.
pub(crate) const fn generic_comment_rules() -> &'static Rules {
    &GENERIC
}
