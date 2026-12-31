//! The host supplies the query so the project index shares the editor's WASM engine.
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, PoisonError, RwLock};

use super::{Emit, SymbolKind, raw_symbol};

/// A definition's name, located in the original UTF-8 input.
#[derive(Debug)]
pub struct PackSymbol {
    /// Byte range of the name.
    pub name: Range<usize>,
    /// Zero-based row.
    pub row: usize,
    /// Byte offset of the name relative to the start of its line.
    pub column: usize,
    /// Kind of declaration.
    pub kind: SymbolKind,
}

/// Background extractor shared between project indexing and the open document outline.
pub type PackSymbolQuery = dyn Fn(&str, &mut dyn FnMut(PackSymbol)) + Send + Sync;

static QUERIES: RwLock<BTreeMap<&str, Arc<PackSymbolQuery>>> = RwLock::new(BTreeMap::new());

/// Registers or removes a pack's query. Running searches may finish on the previous grammar.
pub fn set_pack_symbol_query(id: &'static str, query: Option<Arc<PackSymbolQuery>>) {
    let mut queries = QUERIES.write().unwrap_or_else(PoisonError::into_inner);
    if let Some(query) = query {
        queries.insert(id, query);
    } else {
        queries.remove(id);
    }
}

pub(super) fn extract(key: &str, source: &str, out: Emit<'_>) {
    let query = QUERIES
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(key)
        .cloned();
    let Some(query) = query else { return };
    query(source, &mut |capture| {
        let start = capture.name.start;
        let Some(line_start) = start.checked_sub(capture.column) else {
            return;
        };
        let Some(name) = source
            .get(capture.name)
            .filter(|s| !s.is_empty() && !s.contains('\n'))
        else {
            return;
        };
        let Some(line) = source
            .get(line_start..)
            .and_then(|tail| tail.lines().next())
        else {
            return;
        };
        let Some(prefix) = line.get(..capture.column) else {
            return;
        };
        let Some(row) = capture.row.checked_add(1) else {
            return;
        };
        let mut symbol = raw_symbol(row, line, name, capture.kind, None, None);
        symbol.column = prefix.chars().count() + 1;
        out(symbol);
    });
}

#[cfg(test)]
mod tests {
    use super::{Arc, PackSymbol, SymbolKind, extract, set_pack_symbol_query};

    #[test]
    fn captures_use_character_columns_and_removal_stops_extraction() {
        let source = "intro\nécho foo foo";
        set_pack_symbol_query(
            "example",
            Some(Arc::new(|_, emit| {
                for name in [7..9, 16..19] {
                    emit(PackSymbol {
                        column: name.start - 6,
                        name,
                        row: 1,
                        kind: SymbolKind::Function,
                    });
                }
            })),
        );
        let mut found = Vec::new();
        extract("example", source, &mut |s| {
            found.push((s.name.to_owned(), s.line, s.column));
        });
        set_pack_symbol_query("example", None);
        extract("example", source, &mut |s| {
            found.push((s.name.to_owned(), s.line, s.column));
        });
        assert_eq!(found, [("foo".to_owned(), 2, 10)]);
    }
}
