//! Tree-sitter tags queries for pack-defined languages. References and documentation
//! captures are deliberately ignored. Only the name of a definition enters the index.
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use creso_core::language_addons::AddonError;
use creso_projects::{PackSymbol, PackSymbolQuery, SymbolKind};
use tree_sitter::{Language, Query, QueryCursor, StreamingIterator as _};

use super::{GrammarError, new_parser};

fn definition(capture: &str) -> Option<SymbolKind> {
    Some(match capture.strip_prefix("definition.")? {
        "function" => SymbolKind::Function,
        "method" => SymbolKind::Method,
        "class" => SymbolKind::Class,
        "interface" => SymbolKind::Interface,
        "trait" => SymbolKind::Trait,
        "enum" => SymbolKind::Enum,
        "struct" => SymbolKind::Struct,
        "type" | "constructor" => SymbolKind::Type,
        "constant" => SymbolKind::Const,
        "module" | "namespace" => SymbolKind::Module,
        _ => return None,
    })
}

pub(super) fn compile(
    language: &Language,
    tags: &str,
) -> Result<Arc<PackSymbolQuery>, GrammarError> {
    let query = Query::new(language, tags)?;
    let names = query.capture_names();
    if !names.contains(&"name") || !names.iter().any(|name| definition(name).is_some()) {
        return Err(AddonError::Invalid(tr!("extensions.language_addons.invalid_tags")).into());
    }
    let mut parser = new_parser()?;
    parser.set_language(language)?;
    let parser = Mutex::new(parser);
    Ok(Arc::new(move |source, emit| {
        let tree = parser
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .parse(source, None);
        let Some(tree) = tree else { return };
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(&query, tree.root_node(), source.as_bytes());
        while let Some(found) = matches.next() {
            let mut kind = None;
            let mut name = None;
            for capture in found.captures() {
                if let Some(&label) = query.capture_names().get(capture.index as usize) {
                    if label == "name" {
                        name = Some(capture.node);
                    } else if let Some(def) = definition(label) {
                        kind = Some(def);
                    }
                }
            }
            if let (Some(kind), Some(node)) = (kind, name) {
                let position = node.start_position();
                emit(PackSymbol {
                    name: node.byte_range(),
                    row: position.row,
                    column: position.column,
                    kind,
                });
            }
        }
    }))
}

/// A lazy pack shares the highlighter's language. A failed initialization is logged once.
pub(super) fn lazy(
    key: &'static str,
    tags: String,
    language: impl Fn() -> Result<Language, String> + Send + Sync + 'static,
) -> Arc<PackSymbolQuery> {
    let query = OnceLock::new();
    Arc::new(move |source, emit| {
        let compiled = query.get_or_init(|| {
            language()
                .and_then(|grammar| compile(&grammar, &tags).map_err(|error| error.to_string()))
                .inspect_err(|error| tracing::warn!(key, %error, "cannot load language tags"))
        });
        if let Ok(query) = compiled {
            query(source, emit);
        }
    })
}
