//! The Find References list model: locations grouped by file with line previews, and the rows
//! the list shows (a header per file, then one row per reference).

use std::ops::Range;
use std::path::{Path, PathBuf};

use super::text::{self, FileText, LineIndex, LinePreview};

/// One reference in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReferenceRow {
    pub(crate) path: PathBuf,
    /// One-based line and column (characters); line 1 when the file could not be read.
    pub(crate) line: usize,
    pub(crate) column: usize,
    /// Characters to select when the row opens.
    pub(crate) length: u32,
    /// The line with the match marked; `None` when the file could not be read.
    pub(crate) preview: Option<LinePreview>,
    /// Byte offset of the reference, shown when there is no preview.
    pub(crate) offset: usize,
}

/// The references in one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReferenceGroup {
    pub(crate) path: PathBuf,
    /// Relative to the project root inside it, the full path outside.
    pub(crate) label: String,
    /// The file is outside the project.
    pub(crate) outside: bool,
    /// Why there are no previews, if there are none.
    pub(crate) note: Option<&'static str>,
    pub(crate) rows: Vec<ReferenceRow>,
}

/// The references of one file. `file` is its text (open document or disk).
pub(crate) fn build_group(
    path: &str,
    ranges: &[Range<usize>],
    file: &FileText,
    root: Option<&Path>,
) -> ReferenceGroup {
    let path = text::location_path(path);
    let (label, outside) = text::path_label(&path, root);
    let note = match file {
        FileText::Text(_) => None,
        FileText::Missing => Some(tr!("language_tools.references.file_not_found")),
        FileText::TooLarge => Some(tr!("language_tools.references.file_too_large_for_previews")),
        FileText::Binary => Some(tr!("language_tools.references.not_a_text_file")),
    };
    let rows = file.text().map_or_else(
        || {
            ranges
                .iter()
                .map(|range| ReferenceRow {
                    path: path.clone(),
                    line: 1,
                    column: 1,
                    length: 0,
                    preview: None,
                    offset: range.start,
                })
                .collect()
        },
        |content| {
            let index = LineIndex::new(content);
            ranges
                .iter()
                .map(|range| {
                    let place = text::place(content, &index, range.start);
                    ReferenceRow {
                        path: path.clone(),
                        line: place.line + 1,
                        column: place.column + 1,
                        length: text::selected_chars(content, &place, range),
                        preview: Some(text::line_preview(content, &place, range)),
                        offset: range.start,
                    }
                })
                .collect()
        },
    );
    ReferenceGroup {
        path,
        label,
        outside,
        note,
        rows,
    }
}

/// A row of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Entry {
    /// The header of group `.0`.
    File(usize),
    /// Reference `.1` of group `.0`.
    Reference(usize, usize),
}

/// The rows of the list: each group's header followed by its references.
pub(crate) fn entries(groups: &[ReferenceGroup]) -> Vec<Entry> {
    groups
        .iter()
        .enumerate()
        .flat_map(|(group, file)| {
            std::iter::once(Entry::File(group))
                .chain((0..file.rows.len()).map(move |row| Entry::Reference(group, row)))
        })
        .collect()
}

/// The reference row `delta` references away from `current` (an index into `entries`),
/// skipping headers and stopping at the ends. `None` without references.
pub(crate) fn step(entries: &[Entry], current: usize, delta: isize) -> Option<usize> {
    let references: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| matches!(entry, Entry::Reference(..)))
        .map(|(index, _)| index)
        .collect();
    let position = references
        .iter()
        .position(|index| *index >= current)
        .unwrap_or_else(|| references.len().saturating_sub(1));
    let last = references.len().checked_sub(1)?;
    let target = position.saturating_add_signed(delta).min(last);
    references.get(target).copied()
}

/// "3 references in 2 files" for the header.
pub(crate) fn summary(groups: &[ReferenceGroup]) -> String {
    let references: usize = groups.iter().map(|group| group.rows.len()).sum();
    let files = tr_n!("language_tools.shared.files", groups.len());
    tr_n!("language_tools.references.references", references, files)
}
