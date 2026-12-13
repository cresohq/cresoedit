//! The ZIP container of an `.xlsx` workbook, kept in memory so saving can copy every
//! untouched entry byte for byte. Reading a part is bounded in size.

use std::collections::HashMap;
use std::io::{Cursor, Read as _};
use std::sync::Arc;

use quick_xml::events::Event;
use zip::ZipArchive;

use crate::WorkbookError;
use crate::xml::{self, Span};

/// Most entries a workbook package may have.
const MAX_ENTRIES: usize = 20_000;
/// Largest uncompressed part that is read.
pub(crate) const MAX_PART: u64 = 160 * 1024 * 1024;

/// The opened ZIP container.
#[derive(Clone)]
pub(crate) struct Package {
    archive: ZipArchive<Cursor<Arc<[u8]>>>,
    /// Entry index by lowercase name (OPC part names are case-insensitive).
    names: HashMap<String, usize>,
}

impl std::fmt::Debug for Package {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Package")
            .field("entries", &self.names.len())
            .finish_non_exhaustive()
    }
}

impl Package {
    /// Opens the ZIP container in `bytes`.
    ///
    /// # Errors
    /// [`WorkbookError::Encrypted`] for an encrypted (OLE) file, [`WorkbookError::Invalid`] when
    /// it is not a ZIP file or has too many entries.
    pub(crate) fn open(bytes: Arc<[u8]>) -> Result<Self, WorkbookError> {
        if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
            return Err(WorkbookError::Encrypted);
        }
        let archive = ZipArchive::new(Cursor::new(bytes))
            .map_err(|error| WorkbookError::Invalid(format!("not a ZIP package ({error})")))?;
        if archive.len() > MAX_ENTRIES {
            return Err(WorkbookError::Invalid("too many parts".into()));
        }
        let names = archive
            .file_names()
            .enumerate()
            .filter_map(|(index, name)| Some((name.ok()?.to_ascii_lowercase(), index)))
            .collect();
        Ok(Self { archive, names })
    }

    pub(crate) fn len(&self) -> usize {
        self.archive.len()
    }

    /// The entry index of part `name` (without a leading `/`).
    pub(crate) fn index(&self, name: &str) -> Option<usize> {
        self.names
            .get(&name.trim_start_matches('/').to_ascii_lowercase())
            .copied()
    }

    /// Every entry name, in archive order.
    pub(crate) fn names(&self) -> Vec<String> {
        self.archive
            .file_names()
            .map(|name| name.map_or_default(std::borrow::Cow::into_owned))
            .collect()
    }

    /// The archive, for copying entries.
    pub(crate) fn archive(&self) -> ZipArchive<Cursor<Arc<[u8]>>> {
        self.archive.clone()
    }

    /// Reads part `name` as UTF-8 text (a byte order mark is dropped), or `None` when the
    /// package has no such part.
    ///
    /// # Errors
    /// [`WorkbookError::Invalid`] when the part is larger than [`MAX_PART`], cannot be
    /// decompressed, or is not UTF-8.
    pub(crate) fn read_text(&self, name: &str) -> Result<Option<String>, WorkbookError> {
        let Some(index) = self.index(name) else {
            return Ok(None);
        };
        let mut archive = self.archive.clone();
        let file = archive
            .by_index(index)
            .map_err(|error| WorkbookError::Invalid(format!("{name}: {error}")))?;
        if file.encrypted() {
            return Err(WorkbookError::Encrypted);
        }
        if file.size() > MAX_PART {
            return Err(WorkbookError::TooLarge);
        }
        let mut bytes = Vec::with_capacity(usize::try_from(file.size()).unwrap_or(0));
        file.take(MAX_PART + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| WorkbookError::Invalid(format!("{name}: {error}")))?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_PART {
            return Err(WorkbookError::TooLarge);
        }
        let mut text = String::from_utf8(bytes)
            .map_err(|_| WorkbookError::Invalid(format!("{name} is not UTF-8")))?;
        if text.starts_with('\u{feff}') {
            text.drain(..'\u{feff}'.len_utf8());
        }
        Ok(Some(text))
    }
}

/// One relationship of a part.
#[derive(Debug, Clone)]
pub(crate) struct Relationship {
    pub(crate) id: String,
    /// The last segment of the relationship type (`worksheet`, `calcChain`, …).
    pub(crate) kind: String,
    /// The target part (resolved against the source part's folder), or the raw target for
    /// external relationships.
    pub(crate) target: String,
    pub(crate) external: bool,
    /// The `<Relationship …/>` element in the rels part.
    pub(crate) span: Span,
}

/// The rels part of `part` (`xl/workbook.xml` → `xl/_rels/workbook.xml.rels`).
pub(crate) fn rels_name(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((folder, file)) => format!("{folder}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

/// Parses the relationships of `part` from its rels text.
///
/// # Errors
/// [`WorkbookError::Invalid`] for malformed XML.
pub(crate) fn parse_rels(part: &str, rels: &str) -> Result<Vec<Relationship>, WorkbookError> {
    let folder = part.rsplit_once('/').map_or("", |(folder, _)| folder);
    let mut reader = xml::reader(rels);
    let mut out = Vec::new();
    loop {
        let (event, span) = xml::next(&mut reader, "relationships")?;
        match event {
            Event::Start(start) | Event::Empty(start)
                if xml::tag_name(&start) == "Relationship" =>
            {
                let external =
                    xml::attr(&start, "TargetMode").is_some_and(|mode| mode == "External");
                let raw = xml::attr(&start, "Target").unwrap_or_default();
                out.push(Relationship {
                    id: xml::attr(&start, "Id").unwrap_or_default(),
                    kind: xml::attr(&start, "Type")
                        .and_then(|kind| kind.rsplit('/').next().map(str::to_owned))
                        .unwrap_or_default(),
                    target: if external { raw } else { resolve(folder, &raw) },
                    external,
                    span,
                });
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

/// Resolves a relative part target against `folder` (`../x` steps up; `/x` is absolute).
pub(crate) fn resolve(folder: &str, target: &str) -> String {
    if let Some(absolute) = target.strip_prefix('/') {
        return absolute.to_owned();
    }
    let mut parts: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    for segment in target.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            segment => parts.push(segment),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_relative_targets() {
        assert_eq!(
            resolve("xl", "worksheets/sheet1.xml"),
            "xl/worksheets/sheet1.xml"
        );
        assert_eq!(
            resolve("xl/worksheets", "../tables/table1.xml"),
            "xl/tables/table1.xml"
        );
        assert_eq!(resolve("xl", "/xl/styles.xml"), "xl/styles.xml");
        assert_eq!(rels_name("xl/workbook.xml"), "xl/_rels/workbook.xml.rels");
        assert_eq!(rels_name("book.xml"), "_rels/book.xml.rels");
    }

    #[test]
    fn parses_relationships() -> Result<(), WorkbookError> {
        let rels = r#"<Relationships><Relationship Id="rId1" Type="http://x/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId9" Type="http://x/hyperlink" Target="https://e.com" TargetMode="External"/></Relationships>"#;
        let parsed = parse_rels("xl/workbook.xml", rels)?;
        assert_eq!(parsed.len(), 2);
        assert!(parsed.first().is_some_and(|rel| rel.kind == "worksheet"
            && rel.target == "xl/worksheets/sheet1.xml"
            && !rel.external));
        assert!(
            parsed
                .get(1)
                .is_some_and(|rel| rel.external && rel.target == "https://e.com")
        );
        Ok(())
    }
}
