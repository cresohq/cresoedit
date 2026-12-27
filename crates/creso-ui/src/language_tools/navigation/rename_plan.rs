//! Rename Symbol before anything changes: every file of the extension's answer is checked
//! against what CresoEdit has (revisions of open files, unsaved changes, the files on disk) and
//! every range against the text, and the preview lists the changed lines. One problem rejects
//! the whole rename.

use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};

use creso_core::{DiskStamp, DocumentId};
use creso_extension_api::language::WorkspaceEdit;

use super::text::{self, FileText, LineIndex};

/// Changed lines shown per file; the count still names every change.
pub(crate) const MAX_PREVIEW_LINES: usize = 200;
/// Longest before or after text shown per changed line, in bytes.
const MAX_LINE_BYTES: usize = 200;

/// What CresoEdit knows about one file of the answer when the preview is built.
#[derive(Debug, Clone)]
pub(crate) enum Source {
    /// Open and followed by the tool that renamed: its revision now. Every edit raises the
    /// revision when it is made, so edits not sent yet always show as a newer revision.
    Followed {
        doc_id: DocumentId,
        revision: u64,
        text: String,
    },
    /// Open, but the extension read the file from disk: the editor's text and the file.
    Open {
        doc_id: DocumentId,
        text: String,
        disk: FileText,
    },
    /// Not open: the file on disk and its stamp when read.
    Closed {
        disk: FileText,
        stamp: Option<DiskStamp>,
    },
}

/// Why a rename cannot be applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PlanError {
    /// An open file changed after the extension computed the rename.
    Stale,
    /// An open file differs from the file on disk the extension read.
    Unsaved(String),
    /// A file could not be read.
    Unreadable(String, &'static str),
    /// An edit does not fit the file's text.
    InvalidRange(String),
    /// An open file cannot be edited.
    ReadOnly(String),
    /// A file was opened in an editor after the preview.
    OpenedSince(String),
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stale => f.write_str(tr!(
                "language_tools.rename_plan.the_file_changed_after_the_extension"
            )),
            Self::Unsaved(file) => f.write_str(&tr!("language_tools.rename_plan.unsaved", file)),
            Self::Unreadable(file, why) => {
                f.write_str(&tr!("language_tools.rename_plan.unreadable", file, why))
            }
            Self::InvalidRange(file) => {
                f.write_str(&tr!("language_tools.rename_plan.invalid_range", file))
            }
            Self::ReadOnly(file) => f.write_str(&tr!("language_tools.rename_plan.read_only", file)),
            Self::OpenedSince(file) => {
                f.write_str(&tr!("language_tools.rename_plan.opened_since", file))
            }
        }
    }
}

impl std::error::Error for PlanError {}

/// Where the edits of one file go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    /// An open editor, as one undo step. `revision` is the tool's revision the edits are for
    /// (followed files); `hash` the editor's text the preview was built from.
    Editor {
        doc_id: DocumentId,
        revision: Option<u64>,
        hash: u64,
    },
    /// The file on disk, written after the preview when it still has this content.
    Disk { hash: u64, stamp: Option<DiskStamp> },
}

/// One changed line (or lines, for an edit across lines) of the preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChangedLine {
    /// One-based line of the first changed line.
    pub(crate) line: usize,
    pub(crate) before: String,
    pub(crate) after: String,
}

/// One file of the rename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlannedFile {
    pub(crate) path: PathBuf,
    pub(crate) label: String,
    pub(crate) target: Target,
    pub(crate) edits: Vec<(Range<usize>, String)>,
    /// The first [`MAX_PREVIEW_LINES`] changed lines.
    pub(crate) lines: Vec<ChangedLine>,
}

/// The checked rename, ready for the preview.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RenamePlan {
    pub(crate) files: Vec<PlannedFile>,
}

impl RenamePlan {
    /// Number of edits in all files.
    pub(crate) fn edit_count(&self) -> usize {
        self.files.iter().map(|file| file.edits.len()).sum()
    }
}

/// Checks the answer against `sources` (one per file, in order) and builds the preview.
///
/// # Errors
/// The first problem; nothing may be applied then.
pub(crate) fn plan(
    answer: &WorkspaceEdit,
    sources: &[Source],
    root: Option<&Path>,
) -> Result<RenamePlan, PlanError> {
    let mut files = Vec::with_capacity(answer.files.len());
    for (file, source) in answer.files.iter().zip(sources) {
        if file.edits.is_empty() {
            continue;
        }
        let path = text::location_path(&file.path);
        let label = text::path_label(&path, root).0;
        let (content, target) = match (file.revision, source) {
            (
                Some(expected),
                Source::Followed {
                    doc_id,
                    revision,
                    text,
                },
            ) => {
                if expected != *revision {
                    return Err(PlanError::Stale);
                }
                let target = Target::Editor {
                    doc_id: *doc_id,
                    revision: Some(expected),
                    hash: content_hash([text.as_str()]),
                };
                (text.as_str(), target)
            }
            // Followed files are planned with a revision; without one the extension's text is
            // unknown.
            (Some(_), _) | (None, Source::Followed { .. }) => return Err(PlanError::Stale),
            (None, Source::Open { doc_id, text, disk }) => {
                if disk.text() != Some(text.as_str()) {
                    return Err(PlanError::Unsaved(label));
                }
                let target = Target::Editor {
                    doc_id: *doc_id,
                    revision: None,
                    hash: content_hash([text.as_str()]),
                };
                (text.as_str(), target)
            }
            (None, Source::Closed { disk, stamp }) => {
                let Some(content) = disk.text() else {
                    return Err(PlanError::Unreadable(label, unreadable_reason(disk)));
                };
                let target = Target::Disk {
                    hash: content_hash([content]),
                    stamp: *stamp,
                };
                (content, target)
            }
        };
        let edits: Vec<(Range<usize>, String)> = file
            .edits
            .iter()
            .map(|edit| (edit.range.clone(), edit.text.clone()))
            .collect();
        if !edits_fit(content, &edits) {
            return Err(PlanError::InvalidRange(label));
        }
        let lines = changed_lines(content, &edits);
        files.push(PlannedFile {
            path,
            label,
            target,
            edits,
            lines,
        });
    }
    Ok(RenamePlan { files })
}

/// Why a file could not be used.
pub(crate) fn unreadable_reason(file: &FileText) -> &'static str {
    match file {
        FileText::Text(_) | FileText::Missing => {
            tr!("language_tools.rename_plan.the_file_cannot_be_read")
        }
        FileText::TooLarge => tr!("language_tools.rename_plan.the_file_is_too_large"),
        FileText::Binary => tr!("language_tools.rename_plan.the_file_is_not_utf_8"),
    }
}

/// Whether `edits` are in bounds, on character boundaries, ordered and disjoint.
pub(crate) fn edits_fit(text: &str, edits: &[(Range<usize>, String)]) -> bool {
    let mut previous_end = 0;
    edits.iter().all(|(range, _)| {
        let fits = range.start >= previous_end
            && range.start <= range.end
            && range.end <= text.len()
            && text.is_char_boundary(range.start)
            && text.is_char_boundary(range.end);
        previous_end = range.end;
        fits
    })
}

/// `text` with `edits` applied; `None` when they do not fit.
pub(crate) fn apply_to(text: &str, edits: &[(Range<usize>, String)]) -> Option<String> {
    if !edits_fit(text, edits) {
        return None;
    }
    let added: usize = edits.iter().map(|(_, new)| new.len()).sum();
    let mut out = String::with_capacity(text.len() + added);
    let mut at = 0;
    for (range, new) in edits {
        out.push_str(text.get(at..range.start)?);
        out.push_str(new);
        at = range.end;
    }
    out.push_str(text.get(at..)?);
    Some(out)
}

/// Bytes of changed lines, the first line's index, and the edits in them.
type Span<'a> = (Range<usize>, usize, Vec<&'a (Range<usize>, String)>);

/// The changed lines of fitting `edits`: edits on the same lines form one entry.
pub(crate) fn changed_lines(text: &str, edits: &[(Range<usize>, String)]) -> Vec<ChangedLine> {
    let index = LineIndex::new(text);
    let mut spans: Vec<Span<'_>> = Vec::new();
    for edit in edits {
        let first = index.line(edit.0.start);
        let start = index.line_range(text, first).start;
        let end = index.line_range(text, index.line(edit.0.end)).end;
        match spans.last_mut() {
            Some((span, _, members)) if start <= span.end => {
                span.end = span.end.max(end);
                members.push(edit);
            }
            _ => spans.push((start..end.max(start), first, vec![edit])),
        }
        if spans.len() > MAX_PREVIEW_LINES {
            spans.pop();
            break;
        }
    }
    spans
        .into_iter()
        .map(|(span, line, members)| {
            let before = text.get(span.clone()).unwrap_or_default();
            let relative: Vec<(Range<usize>, String)> = members
                .iter()
                .map(|(range, new)| {
                    (
                        range.start.saturating_sub(span.start)
                            ..range.end.min(span.end).saturating_sub(span.start),
                        new.clone(),
                    )
                })
                .collect();
            let after = apply_to(before, &relative).unwrap_or_default();
            ChangedLine {
                line: line + 1,
                before: shown(before),
                after: shown(&after),
            }
        })
        .collect()
}

/// One line for the preview: trimmed, line breaks shown as `⏎`, cut when long.
fn shown(text: &str) -> String {
    let joined = text.trim().replace("\r\n", "\n").replace('\n', " ⏎ ");
    let end = text::floor_boundary(&joined, MAX_LINE_BYTES);
    match joined.get(..end) {
        Some(cut) if end < joined.len() => format!("{cut}…"),
        _ => joined,
    }
}

/// FNV-1a over the concatenated `chunks`: the same for any split of the same text.
pub(crate) fn content_hash<'a>(chunks: impl IntoIterator<Item = &'a str>) -> u64 {
    const BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    chunks.into_iter().fold(BASIS, |hash, chunk| {
        chunk.bytes().fold(hash, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(PRIME)
        })
    })
}
