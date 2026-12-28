//! Prefix lookups on the [`SymbolIndex`] for the editor completion menu.
//!
//! Lookups walk the case-folded, sorted name table from the prefix onward and stop at the first
//! name that no longer matches, after [`MAX_SYMBOL_COMPLETION_NAMES`] offered names, or after
//! [`MAX_SYMBOL_COMPLETION_SCAN`] definitions, so a key press never scans the whole index.

use std::collections::HashMap;

use creso_core::LanguageId;

use super::packed::SymbolView;
use super::{SymbolIndex, SymbolKind, fold_symbol_name, is_symbol_indexable_language};

/// Most distinct offered names one prefix lookup collects before ranking them.
pub const MAX_SYMBOL_COMPLETION_NAMES: usize = 2048;
/// Most definitions (offered or not) one prefix lookup visits, as a hard bound on its work.
pub const MAX_SYMBOL_COMPLETION_SCAN: usize = 65_536;

/// One project symbol name offered in the completion menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolCompletion {
    /// Short symbol name inserted on accept.
    pub name: String,
    /// Kind of the shown definition.
    pub kind: SymbolKind,
    /// Forward-slash path, relative to the project root, of the shown definition.
    pub relative_path: String,
    /// Other definitions with the same name that are not shown (for example in other files).
    pub other_definitions: usize,
}

/// Best definition seen so far for one name, plus how many definitions share the name.
struct Candidate<'a> {
    shown: SymbolView<'a>,
    count: usize,
}

impl SymbolIndex {
    /// Returns up to `limit` distinct symbol names starting with `prefix` (case-insensitive) for
    /// a file written in `language`.
    ///
    /// Offers functions, classes, interfaces, traits, enums, structs, type aliases, and constants
    /// (no methods or modules). In a file of an indexed language, only symbols of the same
    /// language family are offered; other files (Markdown, plain text, …) get all of them. Names
    /// that match the prefix's case come first, then shorter names, then alphabetical order. The
    /// prefix itself is never offered.
    #[must_use]
    pub fn complete_symbols(
        &self,
        prefix: &str,
        language: LanguageId,
        limit: usize,
    ) -> Vec<SymbolCompletion> {
        if prefix.is_empty() || limit == 0 {
            return Vec::new();
        }
        let folded = fold_symbol_name(prefix);
        let mut candidates: HashMap<&str, Candidate<'_>> = HashMap::new();
        let refs = self.names_from(&folded);
        let refs = refs.get(..MAX_SYMBOL_COMPLETION_SCAN).unwrap_or(refs);
        for refs in refs.chunk_by(|a, b| self.same_folded_name(*a, *b)) {
            let in_range = refs
                .first()
                .and_then(|sym_ref| self.symbol(*sym_ref))
                .is_some_and(|sym| starts_with_folded(sym.name(), &folded));
            if !in_range || candidates.len() >= MAX_SYMBOL_COMPLETION_NAMES {
                break;
            }
            for sym_ref in refs {
                let Some(sym) = self.symbol(*sym_ref) else {
                    continue;
                };
                if sym.name() == prefix || !offers_symbol(sym, language) {
                    continue;
                }
                add_candidate(&mut candidates, sym);
            }
        }

        let mut ranked: Vec<Candidate<'_>> = candidates.into_values().collect();
        ranked.sort_by(|a, b| {
            let a_name = a.shown.name();
            let b_name = b.shown.name();
            b_name
                .starts_with(prefix)
                .cmp(&a_name.starts_with(prefix))
                .then_with(|| a_name.len().cmp(&b_name.len()))
                .then_with(|| a_name.cmp(b_name))
        });
        ranked.iter().take(limit).map(to_completion).collect()
    }

    /// Returns the completion details for the exact symbol `name` in a file written in
    /// `language`, under the same rules as [`Self::complete_symbols`].
    #[must_use]
    pub fn symbol_completion(&self, name: &str, language: LanguageId) -> Option<SymbolCompletion> {
        let mut best: Option<Candidate<'_>> = None;
        for sym in self
            .symbols_by_name(name)
            .filter(|sym| offers_symbol(*sym, language))
        {
            match best.as_mut() {
                Some(candidate) => candidate.add(sym),
                None => {
                    best = Some(Candidate {
                        shown: sym,
                        count: 1,
                    });
                }
            }
        }
        best.as_ref().map(to_completion)
    }
}

impl<'a> Candidate<'a> {
    /// Counts another definition of the same name, keeping the one that sorts first by path and
    /// line so the shown file does not depend on index order.
    fn add(&mut self, sym: SymbolView<'a>) {
        self.count += 1;
        if (sym.relative_path(), sym.line()) < (self.shown.relative_path(), self.shown.line()) {
            self.shown = sym;
        }
    }
}

/// Records `sym` under its name.
fn add_candidate<'a>(candidates: &mut HashMap<&'a str, Candidate<'a>>, sym: SymbolView<'a>) {
    candidates
        .entry(sym.name())
        .and_modify(|candidate| candidate.add(sym))
        .or_insert(Candidate {
            shown: sym,
            count: 1,
        });
}

fn to_completion(candidate: &Candidate<'_>) -> SymbolCompletion {
    SymbolCompletion {
        name: candidate.shown.name().to_owned(),
        kind: candidate.shown.kind(),
        relative_path: candidate.shown.relative_path().to_owned(),
        other_definitions: candidate.count.saturating_sub(1),
    }
}

/// Whether `name` starts with `folded`, which is in lowercase already.
fn starts_with_folded(name: &str, folded: &str) -> bool {
    name.as_bytes()
        .get(..folded.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(folded.as_bytes()))
}

/// Whether `sym` may be offered while editing a file written in `language`.
fn offers_symbol(sym: SymbolView<'_>, language: LanguageId) -> bool {
    offers_kind(sym.kind())
        && (!is_symbol_indexable_language(language)
            || language_family(sym.language()) == language_family(language))
}

/// Methods need a receiver and modules are rarely typed by name, so neither is offered.
const fn offers_kind(kind: SymbolKind) -> bool {
    !matches!(kind, SymbolKind::Method | SymbolKind::Module)
}

/// Languages whose symbols are usable from each other share one family.
const fn language_family(language: LanguageId) -> LanguageId {
    match language {
        LanguageId::Tsx | LanguageId::JavaScript | LanguageId::Jsx => LanguageId::TypeScript,
        LanguageId::Cpp => LanguageId::C,
        other => other,
    }
}

#[cfg(test)]
mod tests;
