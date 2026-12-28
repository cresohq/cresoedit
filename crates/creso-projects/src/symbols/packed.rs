//! Compact storage for the symbols of one indexed file.
//!
//! All texts of a file (its relative path, signatures, names, containers) share one buffer, and
//! each symbol only keeps ranges into it. A name is normally part of its signature, so it takes no
//! space of its own, and a container is stored once for the members that follow each other.

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_core::LanguageId;

use super::extract::{RawSymbol, extract_symbols};
use super::{SymbolDef, SymbolKind};

/// Byte range of a text that is not empty, so an `Option<Span>` needs no extra space.
#[derive(Debug, Clone, Copy)]
struct Span {
    start: u32,
    end: NonZeroU32,
}

/// One symbol; its texts are ranges in [`FileSymbols::text`].
#[derive(Debug, Clone)]
struct PackedSymbol {
    name: Span,
    signature: Span,
    qualified_name: Option<Span>,
    container: Option<Span>,
    line: u32,
    column: u32,
    kind: SymbolKind,
}

/// All symbols of one indexed file.
#[derive(Debug, Clone)]
pub(super) struct FileSymbols {
    /// Starts with the relative path, followed by the texts of the symbols.
    text: Box<str>,
    relative_path_len: usize,
    symbols: Box<[PackedSymbol]>,
    language: LanguageId,
    /// Absolute path, only where project root and relative path do not give it back (for example
    /// a name that is not valid UTF-8).
    irregular_path: Option<Box<Path>>,
}

/// A symbol inside its [`FileSymbols`].
#[derive(Debug, Clone, Copy)]
pub(super) struct SymbolView<'a> {
    file: &'a FileSymbols,
    symbol: &'a PackedSymbol,
}

/// Packs files one after the other and reuses its buffers, so that only the finished, exactly
/// sized [`FileSymbols`] stay allocated.
#[derive(Default)]
pub(super) struct SymbolPacker {
    text: String,
    symbols: Vec<PackedSymbol>,
    last_container: Option<Span>,
}

impl SymbolPacker {
    /// Extracts and packs the symbols of `source`; `None` when it defines none.
    pub(super) fn pack_source(
        &mut self,
        root: &Path,
        path: &Path,
        relative_path: &str,
        language: LanguageId,
        source: &str,
    ) -> Option<FileSymbols> {
        self.start(relative_path);
        extract_symbols(language, source, &mut |symbol| {
            self.push(&symbol);
        });
        (!self.symbols.is_empty()).then(|| self.finish(root, path, relative_path, language))
    }

    fn start(&mut self, relative_path: &str) {
        self.text.clear();
        self.text.push_str(relative_path);
        self.symbols.clear();
        self.last_container = None;
    }

    /// Adds a symbol. One without a name, or beyond the 4 GiB a [`Span`] reaches, is left out.
    fn push(&mut self, symbol: &RawSymbol<'_>) -> Option<()> {
        let signature = self.append(symbol.signature, symbol.signature_cut)?;
        let name = match symbol.signature.find(symbol.name) {
            Some(at) => {
                let start = signature.start + u32::try_from(at).ok()?;
                span(start, symbol.name.len())?
            }
            None => self.append(symbol.name, false)?,
        };
        let qualified_name = match symbol.qualified_name {
            Some(text) => Some(self.append(text, false)?),
            None => None,
        };
        let container = match symbol.container {
            Some(text) => {
                let known = self
                    .last_container
                    .filter(|last| slice(&self.text, *last) == text);
                self.last_container = Some(match known {
                    Some(last) => last,
                    None => self.append(text, false)?,
                });
                self.last_container
            }
            None => None,
        };
        self.symbols.push(PackedSymbol {
            name,
            signature,
            qualified_name,
            container,
            line: u32::try_from(symbol.line).ok()?,
            column: u32::try_from(symbol.column).ok()?,
            kind: symbol.kind,
        });
        Some(())
    }

    fn append(&mut self, text: &str, cut: bool) -> Option<Span> {
        let start = u32::try_from(self.text.len()).ok()?;
        self.text.push_str(text);
        if cut {
            self.text.push('…');
        }
        span(start, self.text.len() - start as usize)
    }

    fn finish(
        &self,
        root: &Path,
        path: &Path,
        relative_path: &str,
        language: LanguageId,
    ) -> FileSymbols {
        let mut rebuilt = PathBuf::new();
        join_relative(root, relative_path, &mut rebuilt);
        FileSymbols {
            text: Box::from(self.text.as_str()),
            relative_path_len: relative_path.len(),
            symbols: Box::from(self.symbols.as_slice()),
            language,
            irregular_path: (rebuilt.as_os_str() != path.as_os_str()).then(|| Box::from(path)),
        }
    }
}

impl FileSymbols {
    pub(super) fn relative_path(&self) -> &str {
        self.text.get(..self.relative_path_len).unwrap_or_default()
    }

    /// Writes the absolute path of the file into `out`, reusing its memory.
    pub(super) fn write_path(&self, root: &Path, out: &mut PathBuf) {
        match &self.irregular_path {
            Some(path) => {
                out.clear();
                out.push(path);
            }
            None => join_relative(root, self.relative_path(), out),
        }
    }

    pub(super) const fn len(&self) -> usize {
        self.symbols.len()
    }

    pub(super) fn get(&self, index: usize) -> Option<SymbolView<'_>> {
        let symbol = self.symbols.get(index)?;
        Some(SymbolView { file: self, symbol })
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = SymbolView<'_>> {
        self.symbols
            .iter()
            .map(|symbol| SymbolView { file: self, symbol })
    }
}

impl<'a> SymbolView<'a> {
    pub(super) fn name(self) -> &'a str {
        slice(&self.file.text, self.symbol.name)
    }

    pub(super) fn qualified_name(self) -> Option<&'a str> {
        let span = self.symbol.qualified_name?;
        Some(slice(&self.file.text, span))
    }

    pub(super) const fn kind(self) -> SymbolKind {
        self.symbol.kind
    }

    pub(super) fn relative_path(self) -> &'a str {
        self.file.relative_path()
    }

    pub(super) const fn line(self) -> u32 {
        self.symbol.line
    }

    pub(super) const fn language(self) -> LanguageId {
        self.file.language
    }

    /// Copies the symbol out of an index for the project at `root`.
    pub(super) fn to_def(self, root: &Path) -> SymbolDef {
        let mut path = PathBuf::new();
        self.file.write_path(root, &mut path);
        let text = |span| slice(&self.file.text, span).to_owned();
        SymbolDef {
            name: text(self.symbol.name),
            qualified_name: self.symbol.qualified_name.map(text),
            kind: self.symbol.kind,
            path: Arc::from(path),
            relative_path: Arc::from(self.relative_path()),
            line: self.symbol.line as usize,
            column: self.symbol.column as usize,
            signature: text(self.symbol.signature),
            language: self.file.language,
            container: self.symbol.container.map(text),
        }
    }
}

fn span(start: u32, len: usize) -> Option<Span> {
    let end = start.checked_add(u32::try_from(len).ok()?)?;
    (len > 0).then_some(())?;
    Some(Span {
        start,
        end: NonZeroU32::new(end)?,
    })
}

fn slice(text: &str, span: Span) -> &str {
    text.get(span.start as usize..span.end.get() as usize)
        .unwrap_or_default()
}

/// Joins a forward-slash `relative_path` onto `root` with the separators of this system.
fn join_relative(root: &Path, relative_path: &str, out: &mut PathBuf) {
    out.clear();
    out.push(root);
    out.extend(relative_path.split('/'));
}

#[cfg(test)]
pub(super) mod testing {
    use super::{FileSymbols, Path, RawSymbol, SymbolDef, SymbolPacker};
    use creso_core::LanguageId;

    /// Packs symbols that a test wrote by hand.
    pub(in crate::symbols) fn pack(root: &Path, path: &Path, symbols: &[SymbolDef]) -> FileSymbols {
        let first = symbols.first();
        let relative_path = first.map_or_else(
            || crate::tree::relative_display_path(path, root),
            |symbol| symbol.relative_path.to_string(),
        );
        let mut packer = SymbolPacker::default();
        packer.start(&relative_path);
        for symbol in symbols {
            packer.push(&RawSymbol {
                name: &symbol.name,
                qualified_name: symbol.qualified_name.as_deref(),
                kind: symbol.kind,
                line: symbol.line,
                column: symbol.column,
                signature: &symbol.signature,
                signature_cut: false,
                container: symbol.container.as_deref(),
            });
        }
        let language = first.map_or(LanguageId::Rust, |symbol| symbol.language);
        packer.finish(root, path, &relative_path, language)
    }
}

#[cfg(test)]
mod tests;
