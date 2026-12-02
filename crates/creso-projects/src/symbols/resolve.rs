//! Definition and import/file-path resolution for [`SymbolIndex`].

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use creso_core::LanguageId;

use super::extract::{extract_file_symbols, is_ident_char, strip_keyword};
use super::{DefinitionTarget, SymbolDef, SymbolIndex, SymbolKind};
use crate::tree::relative_display_path;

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

/// Parses PHP `namespace` and `use` aliases from `source`.
#[derive(Debug, Default)]
struct PhpImportContext {
    namespace: Option<String>,
    /// Maps short alias (e.g. `Orders`) to FQN (e.g. `App\Services\OrderService`).
    aliases: HashMap<String, String>,
    /// Normalized lowercase path suffixes from imported FQNs for ranking boosts.
    imported_fqns: HashSet<String>,
}

impl PhpImportContext {
    fn parse(source: &str) -> Self {
        let mut ctx = Self::default();
        for raw_line in source.lines() {
            let trimmed = raw_line.trim();
            if let Some(rest) = strip_keyword(trimmed, "namespace") {
                let ns = rest
                    .trim_start()
                    .trim_end_matches(|c: char| c == ';' || c == '{' || c.is_whitespace())
                    .trim_start_matches('\\');
                if !ns.is_empty() {
                    ctx.namespace = Some(ns.to_owned());
                }
            } else if let Some(rest) = strip_keyword(trimmed, "use") {
                let rest = rest.trim_start();
                // Skip closure `use ($var)` or `use function`/`use const` prefix cleanly.
                if rest.starts_with('(') {
                    continue;
                }
                let rest = strip_keyword(rest, "function")
                    .or_else(|| strip_keyword(rest, "const"))
                    .map_or(rest, str::trim_start);
                let stmt = rest.trim_end_matches(';').trim();
                // Handle grouped uses: `use App\Models\{User, Order as Ord};`
                if let Some((prefix, group)) = stmt.split_once('{') {
                    let prefix = prefix
                        .trim()
                        .trim_start_matches('\\')
                        .trim_end_matches('\\');
                    let body = group.trim_end_matches('}');
                    for part in body.split(',') {
                        ctx.insert_use_clause(prefix, part.trim());
                    }
                } else {
                    for part in stmt.split(',') {
                        ctx.insert_use_clause("", part.trim());
                    }
                }
            }
        }
        ctx
    }

    fn insert_use_clause(&mut self, prefix: &str, clause: &str) {
        if clause.is_empty() {
            return;
        }
        let (raw_fqn, explicit_alias) = clause
            .split_once(" as ")
            .or_else(|| clause.split_once(" AS "))
            .map_or((clause, None), |(f, a)| (f.trim(), Some(a.trim())));
        let clean = raw_fqn.trim_start_matches('\\');
        let fqn = if prefix.is_empty() {
            clean.to_owned()
        } else {
            format!("{prefix}\\{clean}")
        };
        let short = explicit_alias
            .map(str::to_owned)
            .or_else(|| fqn.rsplit('\\').next().map(str::to_owned));
        if let Some(short_name) = short
            && !short_name.is_empty()
        {
            self.imported_fqns.insert(fqn.to_ascii_lowercase());
            self.aliases.insert(short_name, fqn);
        }
    }

    fn resolve_fqn(&self, short_or_qualified: &str) -> Option<String> {
        if let Some(stripped) = short_or_qualified.strip_prefix('\\') {
            return Some(stripped.to_owned());
        }
        if let Some((head, tail)) = short_or_qualified.split_once('\\') {
            if let Some(mapped) = self.aliases.get(head) {
                return Some(format!("{mapped}\\{tail}"));
            }
            if let Some(ns) = &self.namespace {
                return Some(format!("{ns}\\{short_or_qualified}"));
            }
            return Some(short_or_qualified.to_owned());
        }
        if let Some(mapped) = self.aliases.get(short_or_qualified) {
            return Some(mapped.clone());
        }
        self.namespace
            .as_deref()
            .map(|ns| format!("{ns}\\{short_or_qualified}"))
    }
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

    if let Some(indexed) = index.by_name.get(&token.text) {
        for sym in indexed {
            if !same_language_family(sym.language, language) {
                continue;
            }
            if current_file.is_some_and(|cur| paths_equal(&sym.path, cur)) {
                continue;
            }
            candidates.push(sym.clone());
        }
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
                path: sym.path,
                relative_path: sym.relative_path,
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

fn resolve_php_direct(
    index: &SymbolIndex,
    ctx: &PhpImportContext,
    token: &CursorToken,
    source: &str,
    current_file: Option<&Path>,
    line_no: usize,
) -> Option<Vec<DefinitionTarget>> {
    if token.is_php_variable {
        let var_name = format!("${}", token.text);
        if let Some(type_name) = infer_php_variable_type(source, &var_name)
            && let Some(fqn) = ctx.resolve_fqn(&type_name)
        {
            let mut hits = find_by_fqn(index, &fqn, current_file, line_no);
            if !hits.is_empty() {
                return Some(hits);
            }
            if let Some(psr4_path) = index.resolve_psr4_class_path(&fqn) {
                hits.push(definition_target_from_php_file(
                    index, psr4_path, &fqn, &type_name,
                ));
                return Some(hits);
            }
        }
        return None;
    }

    if let Some(fqn) = php_target_fqn(token, ctx) {
        let mut fqn_hits = find_by_fqn(index, &fqn, current_file, line_no);
        if !fqn_hits.is_empty() {
            return Some(fqn_hits);
        }
        if let Some(psr4_path) = index.resolve_psr4_class_path(&fqn) {
            fqn_hits.push(definition_target_from_php_file(
                index,
                psr4_path,
                &fqn,
                &token.text,
            ));
            return Some(fqn_hits);
        }
    }

    if token.is_member_access
        && let Some(var_name) = token.qualifier.as_deref()
        && var_name.starts_with('$')
        && var_name != "$this"
        && let Some(type_name) = infer_php_variable_type(source, var_name)
        && let Some(fqn) = ctx.resolve_fqn(&type_name)
        && let Some(psr4_path) = index.resolve_psr4_class_path(&fqn)
        && let Some(member_hit) = find_member_in_php_file(index, &psr4_path, &token.text, 1300)
    {
        return Some(vec![member_hit]);
    }

    None
}

fn php_target_fqn(token: &CursorToken, ctx: &PhpImportContext) -> Option<String> {
    if token.is_member_access {
        return None;
    }
    if let Some(qual) = &token.qualifier
        && (qual.contains('\\') || qual.starts_with('\\'))
    {
        let full = format!("{qual}\\{}", token.text);
        return ctx.resolve_fqn(&full);
    }
    if ctx.aliases.contains_key(&token.text) {
        return ctx.resolve_fqn(&token.text);
    }
    // Check if first char is uppercase (typical PHP class/interface/trait/enum) and in current namespace.
    if token
        .text
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_uppercase())
    {
        return ctx.resolve_fqn(&token.text);
    }
    None
}

fn find_by_fqn(
    index: &SymbolIndex,
    fqn: &str,
    current_file: Option<&Path>,
    current_line: usize,
) -> Vec<DefinitionTarget> {
    let short = fqn.rsplit('\\').next().unwrap_or(fqn);
    let Some(list) = index.by_name.get(short) else {
        return Vec::new();
    };
    list.iter()
        .filter(|sym| {
            sym.qualified_name
                .as_deref()
                .is_some_and(|q| q.eq_ignore_ascii_case(fqn))
                && !(current_file.is_some_and(|cur| paths_equal(&sym.path, cur))
                    && sym.line == current_line)
        })
        .map(|sym| DefinitionTarget {
            path: sym.path.clone(),
            relative_path: sym.relative_path.clone(),
            line: sym.line,
            column: sym.column,
            name: sym.name.clone(),
            signature: sym.signature.clone(),
            kind: sym.kind,
            score: 1500,
        })
        .collect()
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

fn resolve_import_or_path_link(
    index: &SymbolIndex,
    current_file: Option<&Path>,
    line_text: &str,
    line_start: usize,
    abs_offset: usize,
    language: LanguageId,
) -> Option<(Range<usize>, DefinitionTarget)> {
    let col_byte = abs_offset.saturating_sub(line_start);

    // PHP `use Foo\Bar\Baz;` statement link.
    if language == LanguageId::Php
        && let Some((range, fqn)) = php_use_target_at(line_text, line_start, col_byte)
    {
        let short = fqn.rsplit('\\').next().unwrap_or(&fqn);
        if let Some(list) = index.by_name.get(short)
            && let Some(sym) = list.iter().find(|s| {
                s.qualified_name
                    .as_deref()
                    .is_some_and(|q| q.eq_ignore_ascii_case(&fqn))
            })
        {
            return Some((
                range,
                DefinitionTarget {
                    path: sym.path.clone(),
                    relative_path: sym.relative_path.clone(),
                    line: sym.line,
                    column: sym.column,
                    name: sym.name.clone(),
                    signature: sym.signature.clone(),
                    kind: sym.kind,
                    score: 1600,
                },
            ));
        }
        if let Some(path) = index.resolve_psr4_class_path(&fqn) {
            return Some((
                range,
                definition_target_from_php_file(index, path, &fqn, short),
            ));
        }
    }

    // Rust `mod foo;` -> `foo.rs` or `foo/mod.rs`.
    if language == LanguageId::Rust
        && let Some(cur) = current_file
        && let Some((range, mod_name)) = rust_mod_at(line_text, line_start, col_byte)
        && let Some(path) = resolve_rust_mod_file(cur, &mod_name)
    {
        let rel = relative_display_path(&path, &index.root);
        return Some((
            range,
            DefinitionTarget {
                path,
                relative_path: rel,
                line: 1,
                column: 1,
                name: mod_name,
                signature: line_text.trim().to_owned(),
                kind: SymbolKind::Module,
                score: 1500,
            },
        ));
    }

    // Quoted relative file path in imports/includes/requires (`'./foo'`, `"../bar.php"`, etc.).
    if let Some((range, raw_path)) = quoted_path_at(line_text, line_start, col_byte)
        && let Some(cur) = current_file
        && let Some(resolved) = resolve_relative_import_path(cur, &index.root, &raw_path, language)
    {
        let rel = relative_display_path(&resolved, &index.root);
        let name = resolved
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&raw_path)
            .to_owned();
        return Some((
            range,
            DefinitionTarget {
                path: resolved,
                relative_path: rel,
                line: 1,
                column: 1,
                name,
                signature: rel_file_label(&raw_path),
                kind: SymbolKind::Module,
                score: 1450,
            },
        ));
    }

    None
}

fn rel_file_label(raw: &str) -> String {
    format!("Open file {raw}")
}

/// Reads an autoloaded PHP file on demand to extract the exact class/interface line & signature.
fn definition_target_from_php_file(
    index: &SymbolIndex,
    path: PathBuf,
    fqn: &str,
    fallback_name: &str,
) -> DefinitionTarget {
    let rel = relative_display_path(&path, &index.root);
    let short = fqn.rsplit('\\').next().unwrap_or(fallback_name);
    if let Ok(source) = std::fs::read_to_string(&path) {
        let symbols = extract_file_symbols(&path, &rel, LanguageId::Php, &source);
        if let Some(sym) = symbols.into_iter().find(|s| {
            s.name.eq_ignore_ascii_case(short)
                && matches!(
                    s.kind,
                    SymbolKind::Class
                        | SymbolKind::Interface
                        | SymbolKind::Trait
                        | SymbolKind::Enum
                )
        }) {
            return DefinitionTarget {
                path: sym.path,
                relative_path: sym.relative_path,
                line: sym.line,
                column: sym.column,
                name: sym.name,
                signature: sym.signature,
                kind: sym.kind,
                score: 1400,
            };
        }
    }
    DefinitionTarget {
        path,
        relative_path: rel,
        line: 1,
        column: 1,
        name: short.to_owned(),
        signature: format!("class {fqn}"),
        kind: SymbolKind::Class,
        score: 1200,
    }
}

/// Finds a method or constant inside an autoloaded PHP file (e.g. a `vendor/` interface).
fn find_member_in_php_file(
    index: &SymbolIndex,
    path: &Path,
    member_name: &str,
    score: i32,
) -> Option<DefinitionTarget> {
    let source = std::fs::read_to_string(path).ok()?;
    let rel = relative_display_path(path, &index.root);
    let symbols = extract_file_symbols(path, &rel, LanguageId::Php, &source);
    let sym = symbols.into_iter().find(|s| s.name == member_name)?;
    Some(DefinitionTarget {
        path: sym.path,
        relative_path: sym.relative_path,
        line: sym.line,
        column: sym.column,
        name: sym.name,
        signature: sym.signature,
        kind: sym.kind,
        score,
    })
}

/// Lightweight lookup of a PHP type hint for `$var` (e.g. `ServerRequestInterface $request` or
/// `private ServerRequestInterface $request`).
fn infer_php_variable_type(source: &str, var_name: &str) -> Option<String> {
    let mut search_from = 0usize;
    while let Some(rel) = source.get(search_from..)?.find(var_name) {
        let abs = search_from + rel;
        let after = abs + var_name.len();
        let after_ok = source
            .get(after..)
            .and_then(|s| s.chars().next())
            .is_none_or(|c| !is_ident_char(c));
        if after_ok {
            let before = source.get(..abs)?.trim_end();
            let mut type_start = before.len();
            for (idx, ch) in before.char_indices().rev() {
                if is_ident_char(ch) || ch == '\\' {
                    type_start = idx;
                } else {
                    break;
                }
            }
            let raw_type = before.get(type_start..)?.trim_start_matches('?');
            if !raw_type.is_empty()
                && !is_common_keyword(raw_type)
                && raw_type
                    .rsplit('\\')
                    .next()
                    .and_then(|s| s.chars().next())
                    .is_some_and(|c| c.is_ascii_uppercase())
            {
                return Some(raw_type.to_owned());
            }
        }
        search_from = after;
    }
    None
}

fn php_use_target_at(
    line_text: &str,
    line_start: usize,
    col_byte: usize,
) -> Option<(Range<usize>, String)> {
    let trimmed = line_text.trim_start();
    let indent = line_text.len().saturating_sub(trimmed.len());
    let rest = strip_keyword(trimmed, "use")?.trim_start();
    if rest.starts_with('(') {
        return None;
    }
    let fqn_start = line_text.len().saturating_sub(rest.len());
    let fqn_part = rest.split([';', '{']).next()?.trim();
    let fqn_clean = fqn_part
        .split(" as ")
        .next()
        .unwrap_or(fqn_part)
        .trim()
        .trim_start_matches('\\');
    if fqn_clean.is_empty() {
        return None;
    }
    let fqn_end = (fqn_start + fqn_part.len()).min(line_text.len());
    if col_byte < indent || col_byte > fqn_end {
        return None;
    }
    Some((
        (line_start + fqn_start)..(line_start + fqn_end),
        fqn_clean.to_owned(),
    ))
}

fn rust_mod_at(
    line_text: &str,
    line_start: usize,
    col_byte: usize,
) -> Option<(Range<usize>, String)> {
    let trimmed = line_text.trim_start();
    if !trimmed.ends_with(';') {
        return None;
    }
    let mod_pos = line_text.find("mod ")?;
    let name_start = mod_pos + 4;
    let rest = line_text.get(name_start..)?;
    let name_len = rest
        .bytes()
        .take_while(|b| is_ident_char(char::from(*b)))
        .count();
    if name_len == 0 {
        return None;
    }
    let name_end = name_start + name_len;
    if col_byte < name_start || col_byte > name_end {
        return None;
    }
    let name = line_text.get(name_start..name_end)?.to_owned();
    Some(((line_start + name_start)..(line_start + name_end), name))
}

fn resolve_rust_mod_file(current_file: &Path, mod_name: &str) -> Option<PathBuf> {
    let dir = current_file.parent()?;
    let stem = current_file.file_stem().and_then(|s| s.to_str())?;
    let mut candidates = vec![
        dir.join(format!("{mod_name}.rs")),
        dir.join(mod_name).join("mod.rs"),
    ];
    if stem != "mod" && stem != "lib" && stem != "main" {
        candidates.push(dir.join(stem).join(format!("{mod_name}.rs")));
        candidates.push(dir.join(stem).join(mod_name).join("mod.rs"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn quoted_path_at(
    line_text: &str,
    line_start: usize,
    col_byte: usize,
) -> Option<(Range<usize>, String)> {
    // Only treat quoted strings as file links on import/include/require/from lines.
    let lower = line_text.to_ascii_lowercase();
    let is_import_line = lower.contains("import")
        || lower.contains("require")
        || lower.contains("include")
        || lower.contains("from ");
    if !is_import_line {
        return None;
    }

    let bytes = line_text.as_bytes();
    let col = col_byte.min(bytes.len());
    // Scan backwards for opening quote and forwards for matching closing quote.
    let mut open_idx = None;
    let mut quote_char = b'"';
    for i in (0..col).rev() {
        let b = *bytes.get(i)?;
        if b == b'\'' || b == b'"' {
            open_idx = Some(i);
            quote_char = b;
            break;
        }
    }
    let open = open_idx?;
    let close_rel = line_text.get(open + 1..)?.find(char::from(quote_char))?;
    let close = open + 1 + close_rel;
    if col > close {
        return None;
    }
    let inner = line_text.get(open + 1..close)?.trim();
    if inner.is_empty() || inner.starts_with("http://") || inner.starts_with("https://") {
        return None;
    }
    Some((
        (line_start + open + 1)..(line_start + close),
        inner.to_owned(),
    ))
}

fn resolve_relative_import_path(
    current_file: &Path,
    project_root: &Path,
    raw: &str,
    language: LanguageId,
) -> Option<PathBuf> {
    let clean = raw.trim_start_matches('/');
    let base_dir = current_file.parent()?;
    let direct = if raw.starts_with('/') {
        // Handle PHP `__DIR__ . '/foo.php'` where the quoted literal starts with `/`.
        let from_dir = base_dir.join(clean);
        if from_dir.is_file() {
            return Some(from_dir);
        }
        project_root.join(clean)
    } else {
        base_dir.join(raw)
    };
    if direct.is_file() {
        return Some(direct);
    }

    let exts: &[&str] = match language {
        LanguageId::TypeScript | LanguageId::Tsx | LanguageId::JavaScript | LanguageId::Jsx => {
            &["ts", "tsx", "js", "jsx", "mts", "mjs", "json"]
        }
        LanguageId::Php => &["php", "phtml"],
        LanguageId::Css => &["css", "scss"],
        LanguageId::C | LanguageId::Cpp => &["h", "hpp", "c", "cpp"],
        _ => &[],
    };

    for ext in exts {
        let with_ext = PathBuf::from(format!("{}.{ext}", direct.display()));
        if with_ext.is_file() {
            return Some(with_ext);
        }
    }
    if matches!(
        language,
        LanguageId::TypeScript | LanguageId::Tsx | LanguageId::JavaScript | LanguageId::Jsx
    ) {
        for idx in ["index.ts", "index.tsx", "index.js", "index.jsx"] {
            let candidate = direct.join(idx);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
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
