//! Symbols of PHP files, with their fully-qualified names.

use super::{
    Emit, brace_delta, is_comment_line, raw_symbol, strip_keyword, strip_leading_words, take_ident,
};
use crate::symbols::SymbolKind;

pub(super) fn extract_php_symbols(source: &str, out: Emit<'_>) {
    let mut in_block_comment = false;
    let mut namespace: Option<&str> = None;
    let mut current_container: Option<(&str, isize)> = None;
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
        let container_name = current_container.map(|(name, _)| name);

        if let Some((kind, rest)) = strip_php_type_keyword(after_mods)
            && let Some(name) = take_ident(rest)
        {
            let qualified =
                Some(namespace.map_or_else(|| name.to_owned(), |ns| format!("{ns}\\{name}")));
            out(raw_symbol(
                line_no,
                raw_line,
                name,
                kind,
                qualified.as_deref(),
                None,
            ));
            current_container = Some((name, brace_depth));
        } else if let Some(rest) = strip_keyword(after_mods, "function") {
            let rest = rest.trim_start().trim_start_matches('&').trim_start();
            if let Some(name) = take_ident(rest) {
                let kind = if container_name.is_some() {
                    SymbolKind::Method
                } else {
                    SymbolKind::Function
                };
                let qualified = php_member_fqn(namespace, container_name, name);
                out(raw_symbol(
                    line_no,
                    raw_line,
                    name,
                    kind,
                    qualified.as_deref(),
                    container_name,
                ));
            }
        } else if let Some(rest) = strip_keyword(after_mods, "const")
            && let Some(name) = take_ident(rest.trim_start())
        {
            out(raw_symbol(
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
}

fn parse_php_namespace(trimmed: &str) -> Option<&str> {
    let rest = strip_keyword(trimmed, "namespace")?;
    let ns = rest
        .trim_start()
        .trim_end_matches(|c: char| c == ';' || c == '{' || c.is_whitespace())
        .trim_start_matches('\\');
    if ns.is_empty() { None } else { Some(ns) }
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
