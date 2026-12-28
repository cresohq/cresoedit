//! Symbols of JavaScript and TypeScript files.

use super::{
    Emit, brace_delta, is_comment_line, raw_symbol, strip_keyword, strip_leading_words, take_ident,
};
use crate::symbols::SymbolKind;

pub(super) fn extract_js_ts_symbols(source: &str, out: Emit<'_>) {
    let mut in_block_comment = false;
    let mut current_container: Option<(&str, isize)> = None;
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
        let container = current_container.map(|(c, _)| c);

        if let Some((kind, rest)) = strip_js_ts_keyword(after_mods) {
            let rest = rest.trim_start_matches('*').trim_start();
            if let Some(name) = take_ident(rest) {
                out(raw_symbol(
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
                    current_container = Some((name, brace_depth));
                }
            }
        } else if let Some(rest) = strip_keyword(after_mods, "const")
            .or_else(|| strip_keyword(after_mods, "let"))
            .or_else(|| strip_keyword(after_mods, "var"))
            && let Some(name) = take_ident(rest.trim_start())
            && (trimmed.contains("=>") || trimmed.contains("function"))
        {
            out(raw_symbol(
                line_no,
                raw_line,
                name,
                SymbolKind::Function,
                None,
                None,
            ));
        } else if container.is_some()
            && let Some(method_name) = parse_js_class_method(after_mods)
        {
            out(raw_symbol(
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
