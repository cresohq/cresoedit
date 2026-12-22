use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use creso_core::LanguageId;

use super::{
    CursorToken, DefinitionTarget, SymbolIndex, SymbolKind, extract_file_symbols,
    is_common_keyword, is_ident_char, paths_equal, strip_keyword,
};
use crate::tree::relative_display_path;

/// Parses PHP `namespace` and `use` aliases from `source`.
#[derive(Debug, Default)]
pub(super) struct PhpImportContext {
    pub(super) namespace: Option<String>,
    /// Maps short alias (e.g. `Orders`) to FQN (e.g. `App\Services\OrderService`).
    aliases: HashMap<String, String>,
    /// Normalized lowercase path suffixes from imported FQNs for ranking boosts.
    pub(super) imported_fqns: HashSet<String>,
}

impl PhpImportContext {
    pub(super) fn parse(source: &str) -> Self {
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

pub(super) fn resolve_php_direct(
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
    index
        .symbols_by_name(short)
        .filter(|sym| {
            sym.qualified_name
                .as_deref()
                .is_some_and(|q| q.eq_ignore_ascii_case(fqn))
                && !(current_file.is_some_and(|cur| paths_equal(&sym.path, cur))
                    && sym.line == current_line)
        })
        .map(|sym| DefinitionTarget {
            path: sym.path.to_path_buf(),
            relative_path: sym.relative_path.to_string(),
            line: sym.line,
            column: sym.column,
            name: sym.name.clone(),
            signature: sym.signature.clone(),
            kind: sym.kind,
            score: 1500,
        })
        .collect()
}

/// Reads an autoloaded PHP file on demand to extract the exact class/interface line & signature.
pub(super) fn definition_target_from_php_file(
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
                path: sym.path.to_path_buf(),
                relative_path: sym.relative_path.to_string(),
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
        path: sym.path.to_path_buf(),
        relative_path: sym.relative_path.to_string(),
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
