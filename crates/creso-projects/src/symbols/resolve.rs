//! Definition and import/file-path resolution for [`SymbolIndex`].

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use creso_core::LanguageId;

use super::extract::{extract_file_symbols, is_ident_char, strip_keyword};
use super::{DefinitionTarget, SymbolDef, SymbolIndex, SymbolKind};
use crate::tree::relative_display_path;

mod imports;
mod php;

use imports::resolve_import_or_path_link;
use php::{PhpImportContext, resolve_php_direct};

/// Parsed identifier or path token under the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorToken {
    /// Raw symbol text under the caret.
    pub text: String,
    /// UTF-8 byte range of the clickable token inside the source buffer.
    pub range: Range<usize>,
    /// Optional qualifier immediately preceding the token (e.g. `App\Services`, `$this`, `OrderService`).
    pub qualifier: Option<String>,
    /// True when the token follows `->` or `::` (method/member call).
    pub is_member_access: bool,
    /// True when this is a PHP `$variable` token (must not match unrelated project methods).
    pub is_php_variable: bool,
}

/// Resolves definition targets for the token at `byte_offset` inside `source`.
pub(super) fn resolve_definition(
    index: &SymbolIndex,
    current_file: Option<&Path>,
    source: &str,
    byte_offset: usize,
    language: LanguageId,
) -> Option<(Range<usize>, Vec<DefinitionTarget>)> {
    // Only resolve code symbols inside source-code files (never prose/docs like Markdown or TXT).
    if !super::is_symbol_indexable_language(language) {
        return None;
    }

    let offset = clamp_offset(source, byte_offset);
    let (line_no, line_start, line_text) = line_at_offset(source, offset)?;

    // 1. Check direct import / include / mod / string-path links first.
    if let Some((range, target)) =
        resolve_import_or_path_link(index, current_file, line_text, line_start, offset, language)
    {
        return Some((range, vec![target]));
    }

    // 2. Otherwise inspect identifier / member / qualified name under cursor.
    let token = extract_cursor_token(line_text, line_start, offset, language)?;
    if token.text.len() < 2 || is_common_keyword(&token.text) {
        return None;
    }

    let php_ctx = (language == LanguageId::Php).then(|| PhpImportContext::parse(source));

    // 2a. Direct PHP FQN, `use` alias, Composer autoload, typed `$var` or `$var->method` resolution.
    if language == LanguageId::Php
        && let Some(ctx) = &php_ctx
    {
        if let Some(hits) = resolve_php_direct(index, ctx, &token, source, current_file, line_no) {
            return Some((token.range, hits));
        }
        // Never fall back to unrelated project methods/functions when clicking a PHP `$variable`.
        if token.is_php_variable {
            return None;
        }
    }

    // 2b. Collect candidates from the current buffer (fresh!) + project symbol index.
    let mut candidates: Vec<SymbolDef> = Vec::new();
    let current_rel = current_file.map_or_else(
        || String::from("<buffer>"),
        |p| relative_display_path(p, &index.root),
    );
    let buffer_path = current_file.map_or_else(|| PathBuf::from("<buffer>"), Path::to_path_buf);
    let buffer_symbols = extract_file_symbols(&buffer_path, &current_rel, language, source);

    let enclosing_container = find_enclosing_container(&buffer_symbols, line_no);

    for sym in &buffer_symbols {
        if sym.name == token.text {
            candidates.push(sym.clone());
        }
    }

    for sym in index.symbols_by_name(&token.text) {
        if !same_language_family(sym.language, language) {
            continue;
        }
        if current_file.is_some_and(|cur| paths_equal(&sym.path, cur)) {
            continue;
        }
        candidates.push(sym.clone());
    }

    if candidates.is_empty() {
        return None;
    }

    let imported_hints = collect_generic_import_hints(source, language);

    let score_ctx = ScoreContext {
        token: &token,
        current_file,
        language,
        enclosing_container: enclosing_container.as_deref(),
        php_ctx: php_ctx.as_ref(),
        imported_hints: &imported_hints,
    };

    let mut targets: Vec<DefinitionTarget> = candidates
        .into_iter()
        .filter(|sym| {
            // Do not jump to the exact definition line the cursor is already sitting on.
            !(current_file.is_some_and(|cur| paths_equal(&sym.path, cur)) && sym.line == line_no)
        })
        .map(|sym| {
            let score = score_candidate(&sym, &score_ctx);
            DefinitionTarget {
                path: sym.path.to_path_buf(),
                relative_path: sym.relative_path.to_string(),
                line: sym.line,
                column: sym.column,
                name: sym.name,
                signature: sym.signature,
                kind: sym.kind,
                score,
            }
        })
        .collect();

    if targets.is_empty() {
        return None;
    }

    targets.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.relative_path.cmp(&b.relative_path))
            .then_with(|| a.line.cmp(&b.line))
    });
    targets.dedup_by(|a, b| a.path == b.path && a.line == b.line);
    targets.truncate(20);

    Some((token.range, targets))
}

struct ScoreContext<'a> {
    token: &'a CursorToken,
    current_file: Option<&'a Path>,
    language: LanguageId,
    enclosing_container: Option<&'a str>,
    php_ctx: Option<&'a PhpImportContext>,
    imported_hints: &'a HashSet<String>,
}

fn score_candidate(sym: &SymbolDef, ctx: &ScoreContext<'_>) -> i32 {
    let mut score = 0i32;

    if let Some(php_ctx) = ctx.php_ctx
        && let Some(fqn) = &sym.qualified_name
    {
        if php_ctx.imported_fqns.contains(&fqn.to_ascii_lowercase()) {
            score += 900;
        } else if let Some(ns) = &php_ctx.namespace
            && fqn.starts_with(ns)
        {
            score += 450;
        }
    }

    // Method / member call qualifier matching (`$this->foo`, `self::foo`, `OrderService::foo`).
    if ctx.token.is_member_access {
        let target_container = match ctx.token.qualifier.as_deref() {
            Some("$this" | "self" | "static" | "Self" | "this") => ctx.enclosing_container,
            Some(other) => Some(other.rsplit(['\\', ':']).next().unwrap_or(other)),
            None => None,
        };
        if let Some(want) = target_container
            && sym.container.as_deref() == Some(want)
        {
            score += 850;
        }
        if sym.kind == SymbolKind::Method {
            score += 120;
        }
    }

    if ctx
        .current_file
        .is_some_and(|cur| paths_equal(&sym.path, cur))
    {
        score += 500;
    } else if let Some(cur) = ctx.current_file
        && cur.parent().is_some()
        && cur.parent() == sym.path.parent()
    {
        score += 150;
    }

    if same_language_family(sym.language, ctx.language) {
        score += 140;
    }

    if let Some(stem) = sym.path.file_stem().and_then(|s| s.to_str())
        && ctx.imported_hints.contains(&stem.to_ascii_lowercase())
    {
        score += 320;
    }

    let starts_upper = ctx
        .token
        .text
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_uppercase());
    if starts_upper
        && matches!(
            sym.kind,
            SymbolKind::Class
                | SymbolKind::Interface
                | SymbolKind::Trait
                | SymbolKind::Struct
                | SymbolKind::Enum
                | SymbolKind::Type
        )
    {
        score += 80;
    }

    score
}

/// Extracts the identifier under `abs_offset` plus optional qualifier (`$this->`, `Foo::`, `App\Foo`).
pub(super) fn extract_cursor_token(
    line_text: &str,
    line_start: usize,
    abs_offset: usize,
    language: LanguageId,
) -> Option<CursorToken> {
    let col = abs_offset.saturating_sub(line_start).min(line_text.len());
    let mut start = col;
    while start > 0 {
        let prev = line_text.get(..start)?.chars().next_back()?;
        if is_ident_char(prev) {
            start -= prev.len_utf8();
        } else {
            break;
        }
    }
    let mut end = col;
    while end < line_text.len() {
        let next = line_text.get(end..)?.chars().next()?;
        if is_ident_char(next) {
            end += next.len_utf8();
        } else {
            break;
        }
    }
    if start >= end {
        return None;
    }

    let text = line_text.get(start..end)?.to_owned();
    let before = line_text.get(..start).unwrap_or("");

    let member_prefix = before
        .strip_suffix("->")
        .or_else(|| before.strip_suffix("::"))
        .or_else(|| before.strip_suffix('.'));
    let (qualifier, is_member_access) = match member_prefix {
        Some(prefix) => (extract_trailing_qualifier(prefix, language), true),
        None if language == LanguageId::Php => {
            before.strip_suffix('\\').map_or((None, false), |p| {
                (extract_trailing_php_namespace(p), false)
            })
        }
        None => (None, false),
    };

    let is_php_variable = language == LanguageId::Php && before.ends_with('$');
    let range_start = if is_php_variable {
        start.saturating_sub(1)
    } else {
        start
    };

    Some(CursorToken {
        text,
        range: (line_start + range_start)..(line_start + end),
        qualifier,
        is_member_access,
        is_php_variable,
    })
}

fn extract_trailing_qualifier(prefix: &str, language: LanguageId) -> Option<String> {
    let trimmed = prefix.trim_end();
    let mut start = trimmed.len();
    for (idx, ch) in trimmed.char_indices().rev() {
        if is_ident_char(ch)
            || ch == '$'
            || (language == LanguageId::Php && ch == '\\')
            || ch == ':'
        {
            start = idx;
        } else {
            break;
        }
    }
    let qual = trimmed.get(start..)?.trim();
    if qual.is_empty() {
        None
    } else {
        Some(qual.to_owned())
    }
}

fn extract_trailing_php_namespace(prefix: &str) -> Option<String> {
    let trimmed = prefix.trim_end();
    let mut start = trimmed.len();
    for (idx, ch) in trimmed.char_indices().rev() {
        if is_ident_char(ch) || ch == '\\' {
            start = idx;
        } else {
            break;
        }
    }
    let ns = trimmed.get(start..)?.trim();
    if ns.is_empty() {
        None
    } else {
        Some(ns.to_owned())
    }
}

fn collect_generic_import_hints(source: &str, language: LanguageId) -> HashSet<String> {
    let mut hints = HashSet::new();
    for line in source.lines().take(120) {
        let trimmed = line.trim();
        let relevant = match language {
            LanguageId::Rust => trimmed.starts_with("use ") || trimmed.starts_with("mod "),
            LanguageId::TypeScript | LanguageId::Tsx | LanguageId::JavaScript | LanguageId::Jsx => {
                trimmed.starts_with("import ")
            }
            LanguageId::Python => trimmed.starts_with("import ") || trimmed.starts_with("from "),
            LanguageId::Php => trimmed.starts_with("use "),
            _ => false,
        };
        if !relevant {
            continue;
        }
        for part in trimmed.split(|c: char| !is_ident_char(c)) {
            if part.len() >= 2 {
                hints.insert(part.to_ascii_lowercase());
            }
        }
    }
    hints
}

fn find_enclosing_container(symbols: &[SymbolDef], line_no: usize) -> Option<String> {
    let mut active = None;
    for sym in symbols {
        if sym.line > line_no {
            break;
        }
        if matches!(
            sym.kind,
            SymbolKind::Class
                | SymbolKind::Interface
                | SymbolKind::Trait
                | SymbolKind::Struct
                | SymbolKind::Enum
        ) {
            active = Some(sym.name.clone());
        } else if let Some(container) = &sym.container {
            active = Some(container.clone());
        }
    }
    active
}

fn same_language_family(a: LanguageId, b: LanguageId) -> bool {
    if a == b {
        return true;
    }
    let is_js_ts = |lang| {
        matches!(
            lang,
            LanguageId::TypeScript | LanguageId::Tsx | LanguageId::JavaScript | LanguageId::Jsx
        )
    };
    let is_c_cpp = |lang| matches!(lang, LanguageId::C | LanguageId::Cpp);
    (is_js_ts(a) && is_js_ts(b)) || (is_c_cpp(a) && is_c_cpp(b))
}

fn paths_equal(a: &Path, b: &Path) -> bool {
    a == b || (a.canonicalize().ok() == b.canonicalize().ok() && a.exists())
}

fn clamp_offset(source: &str, offset: usize) -> usize {
    let mut idx = offset.min(source.len());
    while idx > 0 && !source.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn line_at_offset(source: &str, offset: usize) -> Option<(usize, usize, &str)> {
    let before = source.get(..offset)?;
    let line_no = before.bytes().filter(|&b| b == b'\n').count() + 1;
    let line_start = before.rfind('\n').map_or(0, |pos| pos + 1);
    let line_end = source
        .get(offset..)?
        .find('\n')
        .map_or(source.len(), |rel| offset + rel);
    let line_text = source.get(line_start..line_end)?.trim_end_matches('\r');
    Some((line_no, line_start, line_text))
}

fn is_common_keyword(word: &str) -> bool {
    matches!(
        word,
        "if" | "else"
            | "elseif"
            | "for"
            | "foreach"
            | "while"
            | "do"
            | "switch"
            | "case"
            | "default"
            | "break"
            | "continue"
            | "return"
            | "try"
            | "catch"
            | "finally"
            | "throw"
            | "new"
            | "true"
            | "false"
            | "null"
            | "none"
            | "None"
            | "Some"
            | "Ok"
            | "Err"
            | "public"
            | "private"
            | "protected"
            | "static"
            | "final"
            | "abstract"
            | "readonly"
            | "function"
            | "class"
            | "interface"
            | "trait"
            | "enum"
            | "struct"
            | "impl"
            | "pub"
            | "fn"
            | "let"
            | "mut"
            | "const"
            | "var"
            | "import"
            | "export"
            | "from"
            | "use"
            | "namespace"
            | "echo"
            | "array"
            | "string"
            | "int"
            | "bool"
            | "float"
            | "void"
            | "mixed"
            | "self"
            | "this"
            | "parent"
    )
}
