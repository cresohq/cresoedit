use std::ops::Range;
use std::path::{Path, PathBuf};

use creso_core::LanguageId;

use super::php::definition_target_from_php_file;
use super::{DefinitionTarget, SymbolIndex, SymbolKind, is_ident_char, strip_keyword};
use crate::tree::relative_display_path;

pub(super) fn resolve_import_or_path_link(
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
        if let Some(sym) = index.symbols_by_name(short).find(|s| {
            s.qualified_name
                .as_deref()
                .is_some_and(|q| q.eq_ignore_ascii_case(&fqn))
        }) {
            return Some((
                range,
                DefinitionTarget {
                    path: sym.path.to_path_buf(),
                    relative_path: sym.relative_path.to_string(),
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
        LanguageId::Css => &["css", "pcss", "postcss", "scss", "sass", "less", "styl"],
        LanguageId::Scss => &["scss", "sass", "css"],
        LanguageId::Less => &["less", "css"],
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
