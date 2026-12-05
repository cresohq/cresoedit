//! Pure Outline logic: the active file's flat symbol list as nested, filterable rows.
//!
//! Symbols carry only the *name* of their container ([`SymbolDef::container`]), no end line, so a
//! member is nested under the latest container-kind symbol with that name defined before it.
//! Members whose container is not defined earlier in the file stay at the top level.

use std::collections::HashMap;

use creso_projects::{SymbolDef, SymbolKind, active_symbols_at_line};

/// One visible Outline row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OutlineRow {
    /// Index into the symbol list the rows were built from.
    pub(crate) symbol: usize,
    /// Nesting depth (0 = top level).
    pub(crate) depth: usize,
}

/// Whether symbols of `kind` can contain other symbols.
const fn is_container_kind(kind: SymbolKind) -> bool {
    matches!(
        kind,
        SymbolKind::Class
            | SymbolKind::Interface
            | SymbolKind::Trait
            | SymbolKind::Enum
            | SymbolKind::Struct
            | SymbolKind::Type
            | SymbolKind::Module
    )
}

/// The parent index of each symbol. A parent always comes before its child, so the result has no
/// cycles.
fn parent_indices(symbols: &[SymbolDef]) -> Vec<Option<usize>> {
    let mut latest_container: HashMap<&str, usize> = HashMap::new();
    let mut parents = Vec::with_capacity(symbols.len());
    for (index, symbol) in symbols.iter().enumerate() {
        let parent = symbol
            .container
            .as_deref()
            .and_then(|name| latest_container.get(name).copied());
        parents.push(parent);
        if is_container_kind(symbol.kind) {
            latest_container.insert(symbol.name.as_str(), index);
        }
    }
    parents
}

/// Builds the nested rows: each symbol follows its parent, siblings keep source order.
///
/// A non-empty `filter` keeps symbols whose name contains it (ignoring case) together with their
/// ancestors, so a match is still shown under its class.
pub(crate) fn build_outline_rows(symbols: &[SymbolDef], filter: &str) -> Vec<OutlineRow> {
    let parents = parent_indices(symbols);
    let filter = filter.trim().to_lowercase();
    let mut visible = vec![filter.is_empty(); symbols.len()];
    if !filter.is_empty() {
        for (index, symbol) in symbols.iter().enumerate() {
            if !symbol.name.to_lowercase().contains(&filter) {
                continue;
            }
            let mut current = Some(index);
            while let Some(at) = current {
                match visible.get_mut(at) {
                    Some(slot) if !*slot => *slot = true,
                    // Already marked: its ancestors are marked too.
                    _ => break,
                }
                current = parents.get(at).copied().flatten();
            }
        }
    }

    let mut children: Vec<Vec<usize>> = vec![Vec::new(); symbols.len()];
    let mut roots = Vec::new();
    for (index, parent) in parents.iter().enumerate() {
        if !visible.get(index).copied().unwrap_or(false) {
            continue;
        }
        match parent.and_then(|parent| children.get_mut(parent)) {
            Some(siblings) => siblings.push(index),
            None => roots.push(index),
        }
    }

    let mut rows = Vec::with_capacity(symbols.len());
    // Depth-first; children are pushed in reverse so they pop in source order.
    let mut stack: Vec<(usize, usize)> = roots.iter().rev().map(|&root| (root, 0)).collect();
    while let Some((index, depth)) = stack.pop() {
        rows.push(OutlineRow {
            symbol: index,
            depth,
        });
        if let Some(kids) = children.get(index) {
            stack.extend(kids.iter().rev().map(|&kid| (kid, depth + 1)));
        }
    }
    rows
}

/// The row to highlight for the cursor on `line_1based`: the innermost symbol containing it, using
/// the same rules as the breadcrumbs ([`active_symbols_at_line`]), or its container when the
/// filter hides the member.
pub(crate) fn active_row(
    rows: &[OutlineRow],
    symbols: &[SymbolDef],
    line_1based: usize,
) -> Option<usize> {
    let chain = active_symbols_at_line(symbols, line_1based);
    chain.iter().rev().find_map(|active| {
        rows.iter().position(|row| {
            symbols
                .get(row.symbol)
                .is_some_and(|symbol| std::ptr::eq(symbol, *active))
        })
    })
}

#[cfg(test)]
mod tests;
