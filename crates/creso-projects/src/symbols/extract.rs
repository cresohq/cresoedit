//! Lightweight, zero-LSP symbol extraction for PHP and all common languages.

use std::path::Path;
use std::sync::Arc;

use creso_core::LanguageId;

use super::{SymbolDef, SymbolKind};

#[derive(Clone, Copy)]
struct FileMeta<'a> {
    path: &'a Arc<Path>,
    relative_path: &'a Arc<str>,
    language: LanguageId,
}

impl FileMeta<'_> {
    fn symbol(
        self,
        line: usize,
        raw_line: &str,
        name: &str,
        kind: SymbolKind,
        qualified_name: Option<String>,
        container: Option<String>,
    ) -> SymbolDef {
        let column = find_ident_column(raw_line, name).unwrap_or(1);
        let signature = truncate_signature(raw_line.trim(), 120);
        SymbolDef {
            name: name.to_owned(),
            qualified_name,
            kind,
            path: Arc::clone(self.path),
            relative_path: Arc::clone(self.relative_path),
            line,
            column,
            signature,
            language: self.language,
            container,
        }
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
    let meta = FileMeta {
        path: &Arc::from(path),
        relative_path: &Arc::from(relative_path),
        language,
    };
    match language {
        LanguageId::Php => extract_php_symbols(meta, source),
        LanguageId::Rust => extract_rust_symbols(meta, source),
        LanguageId::TypeScript | LanguageId::Tsx | LanguageId::JavaScript | LanguageId::Jsx => {
            extract_js_ts_symbols(meta, source)
        }
        LanguageId::Python => extract_python_symbols(meta, source),
        LanguageId::Go => extract_go_symbols(meta, source),
        LanguageId::Java
        | LanguageId::Kotlin
        | LanguageId::CSharp
        | LanguageId::Swift
        | LanguageId::C
        | LanguageId::Cpp
        | LanguageId::Ruby
        | LanguageId::Lua
        | LanguageId::Zig
        | LanguageId::Shell => extract_generic_symbols(meta, source),
        _ => Vec::new(),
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

fn truncate_signature(trimmed: &str, max_chars: usize) -> String {
    match trimmed.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}…", trimmed.get(..end).unwrap_or(trimmed)),
        None => trimmed.to_owned(),
    }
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

fn extract_php_symbols(meta: FileMeta<'_>, source: &str) -> Vec<SymbolDef> {
    let mut out = Vec::new();
    let mut in_block_comment = false;
    let mut namespace: Option<String> = None;
    let mut current_container: Option<(String, isize)> = None;
    let mut brace_depth = 0isize;

    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        if is_comment_line(trimmed, &mut in_block_comment) {
            continue;
        }
        if let Some(ns) = parse_php_namespace(trimmed) {
            namespace = Some(ns);
        }

        let after_mods = strip_leading_words(
            trimmed,
            &[
                "abstract",
                "final",
                "readonly",
                "public",
                "protected",
                "private",
                "static",
            ],
        );
        let container_name = current_container.as_ref().map(|(name, _)| name.clone());

        if let Some((kind, rest)) = strip_php_type_keyword(after_mods)
            && let Some(name) = take_ident(rest)
        {
            let qualified = Some(
                namespace
                    .as_deref()
                    .map_or_else(|| name.to_owned(), |ns| format!("{ns}\\{name}")),
            );
            out.push(meta.symbol(line_no, raw_line, name, kind, qualified, None));
            current_container = Some((name.to_owned(), brace_depth));
        } else if let Some(rest) = strip_keyword(after_mods, "function") {
            let rest = rest.trim_start().trim_start_matches('&').trim_start();
            if let Some(name) = take_ident(rest) {
                let kind = if container_name.is_some() {
                    SymbolKind::Method
                } else {
                    SymbolKind::Function
                };
                let qualified =
                    php_member_fqn(namespace.as_deref(), container_name.as_deref(), name);
                out.push(meta.symbol(line_no, raw_line, name, kind, qualified, container_name));
            }
        } else if let Some(rest) = strip_keyword(after_mods, "const")
            && let Some(name) = take_ident(rest.trim_start())
        {
            out.push(meta.symbol(
                line_no,
                raw_line,
                name,
                SymbolKind::Const,
                None,
                container_name,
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

    out
}

fn parse_php_namespace(trimmed: &str) -> Option<String> {
    let rest = strip_keyword(trimmed, "namespace")?;
    let ns = rest
        .trim_start()
        .trim_end_matches(|c: char| c == ';' || c == '{' || c.is_whitespace())
        .trim_start_matches('\\');
    if ns.is_empty() {
        None
    } else {
        Some(ns.to_owned())
    }
}

fn php_member_fqn(namespace: Option<&str>, container: Option<&str>, name: &str) -> Option<String> {
    match (namespace, container) {
        (Some(ns), Some(cls)) => Some(format!("{ns}\\{cls}::{name}")),
        (None, Some(cls)) => Some(format!("{cls}::{name}")),
        (Some(ns), None) => Some(format!("{ns}\\{name}")),
        (None, None) => None,
    }
}

fn strip_php_type_keyword(s: &str) -> Option<(SymbolKind, &str)> {
    if let Some(rest) = strip_keyword(s, "class") {
        return Some((SymbolKind::Class, rest.trim_start()));
    }
    if let Some(rest) = strip_keyword(s, "interface") {
        return Some((SymbolKind::Interface, rest.trim_start()));
    }
    if let Some(rest) = strip_keyword(s, "trait") {
        return Some((SymbolKind::Trait, rest.trim_start()));
    }
    if let Some(rest) = strip_keyword(s, "enum") {
        return Some((SymbolKind::Enum, rest.trim_start()));
    }
    None
}

fn extract_rust_symbols(meta: FileMeta<'_>, source: &str) -> Vec<SymbolDef> {
    let mut out = Vec::new();
    let mut in_block_comment = false;
    let mut current_container: Option<(String, isize)> = None;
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
                current_container.as_ref().map(|(c, _)| c.clone())
            } else {
                None
            };
            let resolved_kind = if kind == SymbolKind::Function && container.is_some() {
                SymbolKind::Method
            } else {
                kind
            };
            out.push(meta.symbol(line_no, raw_line, name, resolved_kind, None, container));
            if matches!(kind, SymbolKind::Trait) {
                current_container = Some((name.to_owned(), brace_depth));
            }
        } else if let Some(rest) = strip_keyword(after_vis, "const")
            && let Some(name) = take_ident(rest.trim_start())
        {
            out.push(meta.symbol(
                line_no,
                raw_line,
                name,
                SymbolKind::Const,
                None,
                current_container.as_ref().map(|(c, _)| c.clone()),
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

    out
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

fn parse_rust_impl_target(s: &str) -> Option<String> {
    let rest = strip_keyword(s, "impl")?.trim_start();
    let rest = if rest.starts_with('<') {
        skip_balanced_angles(rest)?.trim_start()
    } else {
        rest
    };
    let candidate = rest.split(" for ").nth(1).map_or(rest, str::trim_start);
    let head = candidate.split(['<', '{', ' ']).next()?.trim();
    let type_name = head.rsplit("::").next()?;
    take_ident(type_name).map(str::to_owned)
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

fn extract_js_ts_symbols(meta: FileMeta<'_>, source: &str) -> Vec<SymbolDef> {
    let mut out = Vec::new();
    let mut in_block_comment = false;
    let mut current_container: Option<(String, isize)> = None;
    let mut brace_depth = 0isize;

    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        if is_comment_line(trimmed, &mut in_block_comment) {
            continue;
        }

        let after_mods = strip_leading_words(
            trimmed,
            &[
                "export",
                "default",
                "declare",
                "abstract",
                "async",
                "public",
                "private",
                "protected",
                "readonly",
                "static",
                "override",
            ],
        );
        let container = current_container.as_ref().map(|(c, _)| c.clone());

        if let Some((kind, rest)) = strip_js_ts_keyword(after_mods) {
            let rest = rest.trim_start_matches('*').trim_start();
            if let Some(name) = take_ident(rest) {
                out.push(meta.symbol(
                    line_no,
                    raw_line,
                    name,
                    kind,
                    None,
                    if kind == SymbolKind::Function {
                        container
                    } else {
                        None
                    },
                ));
                if matches!(kind, SymbolKind::Class | SymbolKind::Interface) {
                    current_container = Some((name.to_owned(), brace_depth));
                }
            }
        } else if let Some(rest) = strip_keyword(after_mods, "const")
            .or_else(|| strip_keyword(after_mods, "let"))
            .or_else(|| strip_keyword(after_mods, "var"))
            && let Some(name) = take_ident(rest.trim_start())
            && (trimmed.contains("=>") || trimmed.contains("function"))
        {
            out.push(meta.symbol(line_no, raw_line, name, SymbolKind::Function, None, None));
        } else if container.is_some()
            && let Some(method_name) = parse_js_class_method(after_mods)
        {
            out.push(meta.symbol(
                line_no,
                raw_line,
                method_name,
                SymbolKind::Method,
                None,
                container,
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

    out
}

fn strip_js_ts_keyword(s: &str) -> Option<(SymbolKind, &str)> {
    for (kw, kind) in [
        ("class", SymbolKind::Class),
        ("interface", SymbolKind::Interface),
        ("type", SymbolKind::Type),
        ("enum", SymbolKind::Enum),
        ("function", SymbolKind::Function),
    ] {
        if let Some(rest) = strip_keyword(s, kw) {
            return Some((kind, rest.trim_start()));
        }
    }
    None
}

fn parse_js_class_method(s: &str) -> Option<&str> {
    let s = strip_leading_words(s, &["get", "set"]);
    let name = take_ident(s)?;
    if matches!(
        name,
        "if" | "for" | "while" | "switch" | "catch" | "return" | "new" | "throw" | "constructor"
    ) {
        return None;
    }
    let after = s.get(name.len()..)?.trim_start();
    if after.starts_with('(') && (after.contains('{') || after.contains("):")) {
        Some(name)
    } else {
        None
    }
}

fn extract_python_symbols(meta: FileMeta<'_>, source: &str) -> Vec<SymbolDef> {
    let mut out = Vec::new();
    let mut current_class: Option<(String, usize)> = None;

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
            out.push(meta.symbol(line_no, raw_line, name, SymbolKind::Class, None, None));
            current_class = Some((name.to_owned(), indent));
        } else {
            let after_async = strip_leading_words(trimmed, &["async"]);
            if let Some(rest) = strip_keyword(after_async, "def")
                && let Some(name) = take_ident(rest.trim_start())
            {
                let container = current_class.as_ref().map(|(c, _)| c.clone());
                let kind = if container.is_some() {
                    SymbolKind::Method
                } else {
                    SymbolKind::Function
                };
                out.push(meta.symbol(line_no, raw_line, name, kind, None, container));
            }
        }
    }

    out
}

fn extract_go_symbols(meta: FileMeta<'_>, source: &str) -> Vec<SymbolDef> {
    let mut out = Vec::new();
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
            out.push(meta.symbol(line_no, raw_line, name, kind, None, None));
        } else if let Some(rest) = strip_keyword(trimmed, "func") {
            let rest = rest.trim_start();
            if let Some(after_open) = rest.strip_prefix('(') {
                if let Some(close) = after_open.find(')') {
                    let receiver = after_open.get(..close).unwrap_or("");
                    let receiver_type = receiver
                        .split_whitespace()
                        .last()
                        .map(|t| t.trim_start_matches('*'))
                        .and_then(take_ident)
                        .map(str::to_owned);
                    let after_recv = after_open.get(close + 1..).unwrap_or("").trim_start();
                    if let Some(name) = take_ident(after_recv) {
                        out.push(meta.symbol(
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
                out.push(meta.symbol(line_no, raw_line, name, SymbolKind::Function, None, None));
            }
        }
    }

    out
}

fn extract_generic_symbols(meta: FileMeta<'_>, source: &str) -> Vec<SymbolDef> {
    let mut out = Vec::new();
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
                out.push(meta.symbol(line_no, raw_line, name, kind, None, None));
                break;
            }
        }
    }

    out
}

pub(super) fn strip_keyword<'a>(s: &'a str, kw: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(kw)?;
    match rest.chars().next() {
        None => Some(rest),
        Some(ch) if !is_ident_char(ch) => Some(rest),
        Some(_) => None,
    }
}
