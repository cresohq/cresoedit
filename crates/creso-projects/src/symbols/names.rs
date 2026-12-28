//! The name table of the [`SymbolIndex`]: one sorted list of 8-byte references.
//!
//! It is sorted by the name in lowercase, without storing that form: every indexed name is an
//! ASCII identifier (see `take_ident`), so the comparisons fold its bytes as they read them.

use std::cmp::Ordering;

use super::packed::{FileSymbols, SymbolView};
use super::{SymbolIndex, fold_symbol_name};

/// Reference to one symbol of [`SymbolIndex::files`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct SymbolRef {
    file_id: u32,
    symbol_idx: u32,
}

impl SymbolIndex {
    /// Looks up the definition a compact reference points at.
    pub(super) fn symbol(&self, sym_ref: SymbolRef) -> Option<SymbolView<'_>> {
        lookup(&self.files, sym_ref)
    }

    /// Iterates over all indexed symbol definitions matching exact short `name`.
    pub(super) fn symbols_by_name<'a>(
        &'a self,
        name: &'a str,
    ) -> impl Iterator<Item = SymbolView<'a>> + 'a {
        let folded = fold_symbol_name(name);
        self.names_from(&folded)
            .iter()
            .filter_map(|sym_ref| self.symbol(*sym_ref))
            .take_while(move |sym| cmp_folded(sym.name(), &folded).is_eq())
            .filter(move |sym| sym.name() == name)
    }

    /// The part of the name table that starts at the first name not below `folded`.
    pub(super) fn names_from(&self, folded: &str) -> &[SymbolRef] {
        let start = self
            .names
            .partition_point(|sym_ref| cmp_folded(name_of(&self.files, *sym_ref), folded).is_lt());
        self.names.get(start..).unwrap_or_default()
    }

    /// Whether both references have the same name apart from upper and lower case.
    pub(super) fn same_folded_name(&self, a: SymbolRef, b: SymbolRef) -> bool {
        name_of(&self.files, a).eq_ignore_ascii_case(name_of(&self.files, b))
    }

    /// Drops the files `is_stale` picks by slot, with their references.
    pub(super) fn remove_files(&mut self, mut is_stale: impl FnMut(&FileSymbols) -> bool) {
        let mut removed = false;
        for slot in &mut self.files {
            if slot.as_ref().is_some_and(&mut is_stale) {
                *slot = None;
                removed = true;
            }
        }
        if removed {
            let files = &self.files;
            self.names
                .retain(|sym_ref| lookup(files, *sym_ref).is_some());
            self.names.shrink_to_fit();
        }
    }

    /// Adds files that are not in the index yet, reusing free slots.
    pub(super) fn add_files(&mut self, files: impl IntoIterator<Item = FileSymbols>) {
        let mut added = Vec::new();
        let mut next_slot = 0usize;
        for file in files {
            while self.files.get(next_slot).is_some_and(Option::is_some) {
                next_slot += 1;
            }
            let (Ok(file_id), Ok(count)) = (u32::try_from(next_slot), u32::try_from(file.len()))
            else {
                break;
            };
            added.extend((0..count).map(|symbol_idx| SymbolRef {
                file_id,
                symbol_idx,
            }));
            match self.files.get_mut(next_slot) {
                Some(slot) => *slot = Some(file),
                None => self.files.push(Some(file)),
            }
        }
        if added.is_empty() {
            return;
        }
        sort_by_name(&self.files, &mut added);
        self.names = merge(&self.files, &self.names, added);
    }
}

fn lookup(files: &[Option<FileSymbols>], sym_ref: SymbolRef) -> Option<SymbolView<'_>> {
    files
        .get(sym_ref.file_id as usize)?
        .as_ref()?
        .get(sym_ref.symbol_idx as usize)
}

fn name_of(files: &[Option<FileSymbols>], sym_ref: SymbolRef) -> &str {
    lookup(files, sym_ref).map_or("", SymbolView::name)
}

/// Compares an indexed name in lowercase with a text that already is.
fn cmp_folded(name: &str, folded: &str) -> Ordering {
    name.bytes()
        .map(|byte| byte.to_ascii_lowercase())
        .cmp(folded.bytes())
}

fn cmp_refs(files: &[Option<FileSymbols>], a: SymbolRef, b: SymbolRef) -> Ordering {
    let lower = |sym_ref| {
        name_of(files, sym_ref)
            .bytes()
            .map(|byte| byte.to_ascii_lowercase())
    };
    lower(a).cmp(lower(b)).then_with(|| a.cmp(&b))
}

/// Sorts by name, then by file and position. The first bytes of each name decide most comparisons
/// without reading the names themselves.
fn sort_by_name(files: &[Option<FileSymbols>], refs: &mut [SymbolRef]) {
    let mut keyed: Vec<([u8; 8], SymbolRef)> = refs
        .iter()
        .map(|sym_ref| {
            let mut head = [0u8; 8];
            for (to, byte) in head.iter_mut().zip(name_of(files, *sym_ref).bytes()) {
                *to = byte.to_ascii_lowercase();
            }
            (head, *sym_ref)
        })
        .collect();
    keyed.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| cmp_refs(files, a.1, b.1)));
    for (to, (_, sym_ref)) in refs.iter_mut().zip(keyed) {
        *to = sym_ref;
    }
}

/// Merges two sorted lists into one without spare capacity.
fn merge(
    files: &[Option<FileSymbols>],
    known: &[SymbolRef],
    added: Vec<SymbolRef>,
) -> Vec<SymbolRef> {
    let mut merged = Vec::with_capacity(known.len() + added.len());
    let mut rest = known;
    for sym_ref in added {
        let at = rest.partition_point(|other| cmp_refs(files, *other, sym_ref).is_lt());
        let (before, after) = rest.split_at_checked(at).unwrap_or((rest, &[]));
        merged.extend_from_slice(before);
        merged.push(sym_ref);
        rest = after;
    }
    merged.extend_from_slice(rest);
    merged
}
