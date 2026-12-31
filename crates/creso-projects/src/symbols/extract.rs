//! Lightweight, zero-LSP symbol extraction for PHP and all common languages.

use std::path::Path;
use std::sync::Arc;

use creso_core::LanguageId;

use super::{SymbolDef, SymbolKind};

mod js;
pub(super) mod packs;
mod php;

use js::extract_js_ts_symbols;
use php::extract_php_symbols;

/// One definition as the extractors find it, borrowed from the source text.
pub(super) struct RawSymbol<'a> {
    pub(super) name: &'a str,
    pub(super) qualified_name: Option<&'a str>,
    pub(super) kind: SymbolKind,
    pub(super) line: usize,
    pub(super) column: usize,
    /// Trimmed line, up to [`MAX_SIGNATURE_CHARS`].
    pub(super) signature: &'a str,
    /// Whether the line goes on after `signature`, which is shown as `…`.
    pub(super) signature_cut: bool,
    pub(super) container: Option<&'a str>,
}

type Emit<'e> = &'e mut dyn FnMut(RawSymbol<'_>);

/// Longest signature preview, in characters.
const MAX_SIGNATURE_CHARS: usize = 120;

fn raw_symbol<'a>(
    line: usize,
    raw_line: &'a str,
    name: &'a str,
    kind: SymbolKind,
    qualified_name: Option<&'a str>,
    container: Option<&'a str>,
) -> RawSymbol<'a> {
    let trimmed = raw_line.trim();
    let cut = trimmed.char_indices().nth(MAX_SIGNATURE_CHARS);
    RawSymbol {
        name,
        qualified_name,
        kind,
        line,
        column: find_ident_column(raw_line, name).unwrap_or(1),
        signature: cut
            .and_then(|(end, _)| trimmed.get(..end))
            .unwrap_or(trimmed),
        signature_cut: cut.is_some(),
        container,
    }
}

/// Extracts top-level and member definitions from `source` for `language`.
///
/// Designed to run in microseconds per file without external processes or full AST builds.
pub fn extract_file_symbols(
    path: &Path,
    relative_path: &str,
    language: LanguageId,
    source: &str,
) -> Vec<SymbolDef> {
    let path: Arc<Path> = Arc::from(path);
    let relative_path: Arc<str> = Arc::from(relative_path);
    let mut out = Vec::new();
    extract_symbols(language, source, &mut |symbol| {
        let cut = if symbol.signature_cut { "…" } else { "" };
        out.push(SymbolDef {
            name: symbol.name.to_owned(),
            qualified_name: symbol.qualified_name.map(str::to_owned),
            kind: symbol.kind,
            path: Arc::clone(&path),
            relative_path: Arc::clone(&relative_path),
            line: symbol.line,
            column: symbol.column,
            signature: format!("{}{cut}", symbol.signature),
            language,
            container: symbol.container.map(str::to_owned),
        });
    });
    out
}

/// Reports every definition in `source` in the order of its lines, at most one per line.
pub(super) fn extract_symbols(language: LanguageId, source: &str, out: Emit<'_>) {
    match language {
        LanguageId::Php => extract_php_symbols(source, out),
        LanguageId::Rust => extract_rust_symbols(source, out),
        LanguageId::TypeScript | LanguageId::Tsx | LanguageId::JavaScript | LanguageId::Jsx => {
            extract_js_ts_symbols(source, out);
        }
        LanguageId::Python => extract_python_symbols(source, out),
        LanguageId::Go => extract_go_symbols(source, out),
        LanguageId::Blood => extract_blood_symbols(source, out),
        LanguageId::Pack(pack) if pack.has_symbols() => packs::extract(pack.spec().id, source, out),
        _ if super::is_symbol_indexable_language(language) => extract_generic_symbols(source, out),
        _ => {}
    }
}

/// Returns the breadcrumb symbol chain enclosing `line_1based` (e.g. `[OrderService, createOrder]`).
pub fn active_symbols_at_line(symbols: &[SymbolDef], line_1based: usize) -> Vec<&SymbolDef> {
    let mut active_container: Option<&SymbolDef> = None;
    let mut active_member: Option<&SymbolDef> = None;

    for sym in symbols {
        if sym.line > line_1based {
            break;
        }
        match sym.kind {
            SymbolKind::Class
            | SymbolKind::Interface
            | SymbolKind::Trait
            | SymbolKind::Enum
            | SymbolKind::Struct
            | SymbolKind::Module => {
                active_container = Some(sym);
                active_member = None;
            }
            SymbolKind::Method | SymbolKind::Function => {
                if sym.container.is_some() {
                    active_member = Some(sym);
                } else {
                    active_container = Some(sym);
                    active_member = None;
                }
            }
            SymbolKind::Type | SymbolKind::Const => {}
        }
    }

    let mut chain = Vec::with_capacity(2);
    if let Some(container) = active_container {
        chain.push(container);
    }
    if let Some(member) = active_member {
        chain.push(member);
    }
    chain
}

/// Finds the 1-based character column of identifier `name` inside `line`.
fn find_ident_column(line: &str, name: &str) -> Option<usize> {
    if name.is_empty() {
        return None;
    }
    let mut search_start = 0usize;
    while let Some(rel) = line.get(search_start..)?.find(name) {
        let abs = search_start + rel;
        let before_ok = abs == 0
            || line
                .get(..abs)
                .and_then(|s| s.chars().next_back())
                .is_none_or(|c| !is_ident_char(c));
        let after_pos = abs + name.len();
        let after_ok = after_pos == line.len()
            || line
                .get(after_pos..)
                .and_then(|s| s.chars().next())
                .is_none_or(|c| !is_ident_char(c));
        if before_ok && after_ok {
            let col = line.get(..abs)?.chars().count() + 1;
            return Some(col);
        }
        search_start = abs + name.len();
    }
    None
}

pub(super) const fn is_ident_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_'
}

pub(super) const fn is_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn take_ident(s: &str) -> Option<&str> {
    let mut chars = s.chars();
    let first = chars.next()?;
    if !is_ident_start(first) {
        return None;
    }
    let mut end = first.len_utf8();
    for ch in chars {
        if is_ident_char(ch) {
            end += ch.len_utf8();
        } else {
            break;
        }
    }
    s.get(..end)
}

fn strip_leading_words<'a>(mut s: &'a str, words: &[&str]) -> &'a str {
    loop {
        let trimmed = s.trim_start();
        let mut matched = false;
        for &word in words {
            if let Some(rest) = trimmed.strip_prefix(word)
                && rest.chars().next().is_some_and(char::is_whitespace)
            {
                s = rest.trim_start();
                matched = true;
                break;
            }
        }
        if !matched {
            return trimmed;
        }
    }
}

fn is_comment_line(trimmed: &str, in_block_comment: &mut bool) -> bool {
    if *in_block_comment {
        if let Some(end) = trimmed.find("*/") {
            *in_block_comment = false;
            let rest = trimmed.get(end + 2..).unwrap_or("").trim();
            return rest.is_empty() || rest.starts_with("//") || rest.starts_with('#');
        }
        return true;
    }
    if trimmed.is_empty()
        || trimmed.starts_with("//")
        || trimmed.starts_with('#')
        || trimmed.starts_with('*')
    {
        return true;
    }
    if trimmed.starts_with("/*") {
        if !trimmed.contains("*/") {
            *in_block_comment = true;
        }
        return true;
    }
    false
}

/// Counts net `{` vs `}` outside string literals on a single line (for lightweight scope tracking).
fn brace_delta(line: &str) -> isize {
    let mut delta = 0isize;
    let mut quote: Option<char> = None;
    let mut escape = false;
    let mut prev = '\0';
    for ch in line.chars() {
        if let Some(q) = quote {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == q {
                quote = None;
            }
            prev = ch;
            continue;
        }
        if prev == '/' && ch == '/' {
            break;
        }
        match ch {
            '\'' | '"' | '`' => quote = Some(ch),
            '{' => delta += 1,
            '}' => delta -= 1,
            _ => {}
        }
        prev = ch;
    }
    delta
}

fn extract_rust_symbols(source: &str, out: Emit<'_>) {
    let mut in_block_comment = false;
    let mut current_container: Option<(&str, isize)> = None;
    let mut brace_depth = 0isize;

    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        if is_comment_line(trimmed, &mut in_block_comment) {
            continue;
        }

        let after_vis = strip_rust_visibility(trimmed);
        let after_mods = strip_leading_words(
            after_vis,
            &["async", concat!("un", "safe"), "extern", "const"],
        );

        if let Some(impl_target) = parse_rust_impl_target(after_mods) {
            current_container = Some((impl_target, brace_depth));
        } else if let Some((kind, rest)) = strip_rust_item_keyword(after_mods)
            && let Some(name) = take_ident(rest)
        {
            let container = if kind == SymbolKind::Function {
                current_container.map(|(c, _)| c)
            } else {
                None
            };
            let resolved_kind = if kind == SymbolKind::Function && container.is_some() {
                SymbolKind::Method
            } else {
                kind
            };
            out(raw_symbol(
                line_no,
                raw_line,
                name,
                resolved_kind,
                None,
                container,
            ));
            if matches!(kind, SymbolKind::Trait) {
                current_container = Some((name, brace_depth));
            }
        } else if let Some(rest) = strip_keyword(after_vis, "const")
            && let Some(name) = take_ident(rest.trim_start())
        {
            out(raw_symbol(
                line_no,
                raw_line,
                name,
                SymbolKind::Const,
                None,
                current_container.map(|(c, _)| c),
            ));
        }

        brace_depth = (brace_depth + brace_delta(trimmed)).max(0);
        if let Some((_, container_base)) = &current_container
            && brace_depth <= *container_base
            && trimmed.contains('}')
        {
            current_container = None;
        }
    }
}

fn strip_rust_visibility(s: &str) -> &str {
    let trimmed = s.trim_start();
    let Some(rest) = trimmed.strip_prefix("pub") else {
        return trimmed;
    };
    if let Some(after_paren) = rest.strip_prefix('(') {
        if let Some(close) = after_paren.find(')') {
            return after_paren.get(close + 1..).unwrap_or("").trim_start();
        }
        return trimmed;
    }
    if rest.chars().next().is_some_and(char::is_whitespace) {
        return rest.trim_start();
    }
    trimmed
}

fn parse_rust_impl_target(s: &str) -> Option<&str> {
    let rest = strip_keyword(s, "impl")?.trim_start();
    let rest = if rest.starts_with('<') {
        skip_balanced_angles(rest)?.trim_start()
    } else {
        rest
    };
    let candidate = rest.split(" for ").nth(1).map_or(rest, str::trim_start);
    let head = candidate.split(['<', '{', ' ']).next()?.trim();
    let type_name = head.rsplit("::").next()?;
    take_ident(type_name)
}

fn skip_balanced_angles(s: &str) -> Option<&str> {
    let mut depth = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '<' => depth += 1,
            '>' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return s.get(idx + 1..);
                }
            }
            _ => {}
        }
    }
    None
}

fn strip_rust_item_keyword(s: &str) -> Option<(SymbolKind, &str)> {
    for (kw, kind) in [
        ("struct", SymbolKind::Struct),
        ("enum", SymbolKind::Enum),
        ("trait", SymbolKind::Trait),
        ("type", SymbolKind::Type),
        ("fn", SymbolKind::Function),
        ("mod", SymbolKind::Module),
        ("static", SymbolKind::Const),
    ] {
        if let Some(rest) = strip_keyword(s, kw) {
            return Some((kind, rest.trim_start()));
        }
    }
    None
}

fn extract_python_symbols(source: &str, out: Emit<'_>) {
    let mut current_class: Option<(&str, usize)> = None;

    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw_line.len().saturating_sub(raw_line.trim_start().len());
        if let Some((_, class_indent)) = &current_class
            && indent <= *class_indent
        {
            current_class = None;
        }

        if let Some(rest) = strip_keyword(trimmed, "class")
            && let Some(name) = take_ident(rest.trim_start())
        {
            out(raw_symbol(
                line_no,
                raw_line,
                name,
                SymbolKind::Class,
                None,
                None,
            ));
            current_class = Some((name, indent));
        } else {
            let after_async = strip_leading_words(trimmed, &["async"]);
            if let Some(rest) = strip_keyword(after_async, "def")
                && let Some(name) = take_ident(rest.trim_start())
            {
                let container = current_class.map(|(c, _)| c);
                let kind = if container.is_some() {
                    SymbolKind::Method
                } else {
                    SymbolKind::Function
                };
                out(raw_symbol(line_no, raw_line, name, kind, None, container));
            }
        }
    }
}

fn extract_go_symbols(source: &str, out: Emit<'_>) {
    let mut in_block_comment = false;

    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        if is_comment_line(trimmed, &mut in_block_comment) {
            continue;
        }

        if let Some(rest) = strip_keyword(trimmed, "type")
            && let Some(name) = take_ident(rest.trim_start())
        {
            let rest_after = rest
                .trim_start()
                .get(name.len()..)
                .unwrap_or("")
                .trim_start();
            let kind = if rest_after.starts_with("struct") {
                SymbolKind::Struct
            } else if rest_after.starts_with("interface") {
                SymbolKind::Interface
            } else {
                SymbolKind::Type
            };
            out(raw_symbol(line_no, raw_line, name, kind, None, None));
        } else if let Some(rest) = strip_keyword(trimmed, "func") {
            let rest = rest.trim_start();
            if let Some(after_open) = rest.strip_prefix('(') {
                if let Some(close) = after_open.find(')') {
                    let receiver = after_open.get(..close).unwrap_or("");
                    let receiver_type = receiver
                        .split_whitespace()
                        .last()
                        .map(|t| t.trim_start_matches('*'))
                        .and_then(take_ident);
                    let after_recv = after_open.get(close + 1..).unwrap_or("").trim_start();
                    if let Some(name) = take_ident(after_recv) {
                        out(raw_symbol(
                            line_no,
                            raw_line,
                            name,
                            SymbolKind::Method,
                            None,
                            receiver_type,
                        ));
                    }
                }
            } else if let Some(name) = take_ident(rest) {
                out(raw_symbol(
                    line_no,
                    raw_line,
                    name,
                    SymbolKind::Function,
                    None,
                    None,
                ));
            }
        }
    }
}

fn extract_blood_symbols(source: &str, out: Emit<'_>) {
    for (idx, line) in source.lines().enumerate() {
        let item = strip_leading_words(line, &["pub", "priv", "linear", "shareable", "extern"]);
        let Some((keyword, rest)) = item.split_once(char::is_whitespace) else {
            continue;
        };
        let kind = match keyword {
            "fn" => SymbolKind::Function,
            "struct" => SymbolKind::Struct,
            "enum" => SymbolKind::Enum,
            "trait" => SymbolKind::Trait,
            "type" => SymbolKind::Type,
            "const" => SymbolKind::Const,
            "service" => SymbolKind::Interface,
            "namespace" | "bundle" | "layer" => SymbolKind::Module,
            _ => continue,
        };
        let rest = rest.trim_start();
        if let Some(name) = take_ident(rest.strip_prefix("r#").unwrap_or(rest)) {
            out(raw_symbol(idx + 1, line, name, kind, None, None));
        }
    }
}

fn extract_generic_symbols(source: &str, out: Emit<'_>) {
    let mut in_block_comment = false;

    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        if is_comment_line(trimmed, &mut in_block_comment) {
            continue;
        }

        let after_mods = strip_leading_words(
            trimmed,
            &[
                "public",
                "private",
                "protected",
                "internal",
                "fileprivate",
                "open",
                "abstract",
                "final",
                "sealed",
                "static",
                "async",
                "override",
                "virtual",
                "export",
                "pub",
                "local",
            ],
        );

        for (kw, kind) in [
            ("class", SymbolKind::Class),
            ("interface", SymbolKind::Interface),
            ("protocol", SymbolKind::Interface),
            ("trait", SymbolKind::Trait),
            ("struct", SymbolKind::Struct),
            ("record", SymbolKind::Struct),
            ("actor", SymbolKind::Class),
            ("enum", SymbolKind::Enum),
            ("module", SymbolKind::Module),
            ("namespace", SymbolKind::Module),
            ("function", SymbolKind::Function),
            ("func", SymbolKind::Function),
            ("fun", SymbolKind::Function),
            ("def", SymbolKind::Function),
            ("fn", SymbolKind::Function),
        ] {
            if let Some(rest) = strip_keyword(after_mods, kw)
                && let Some(name) = take_ident(rest.trim_start())
            {
                out(raw_symbol(line_no, raw_line, name, kind, None, None));
                break;
            }
        }
    }
}

pub(super) fn strip_keyword<'a>(s: &'a str, kw: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(kw)?;
    match rest.chars().next() {
        None => Some(rest),
        Some(ch) if !is_ident_char(ch) => Some(rest),
        Some(_) => None,
    }
}
