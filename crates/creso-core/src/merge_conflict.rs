//! Git conflict markers in a text: finding the blocks, the text a choice puts in a block's place,
//! and whether anything is left to resolve.
//!
//! The scan is tolerant: a block with incomplete, repeated, or nested markers is not reported,
//! and only marks the text as unresolved. So a replacement never works on a guessed range.

use std::ops::Range;

/// Length of a conflict marker. Git writes longer ones for conflicts inside a merge base, which
/// therefore count as text.
const MARKER_LEN: usize = 7;

/// One complete conflict, in byte offsets of the scanned text. Every range covers whole lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictBlock {
    /// The block with its markers and the line break of the closing marker.
    pub range: Range<usize>,
    /// The lines after `<<<<<<<`.
    pub current: Range<usize>,
    /// The lines after `|||||||` (`diff3` and `zdiff3` style only).
    pub base: Option<Range<usize>>,
    /// The lines after `=======`.
    pub incoming: Range<usize>,
    pub labels: ConflictLabels,
}

/// The names behind the markers: usually a branch, a commit, or `HEAD`. Empty when missing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConflictLabels {
    pub current: String,
    pub base: String,
    pub incoming: String,
}

/// What [`scan_conflicts`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConflictScan {
    /// The complete blocks, in text order.
    pub blocks: Vec<ConflictBlock>,
    /// Whether markers are left that belong to no complete block.
    pub damaged: bool,
}

impl ConflictScan {
    /// Whether the text holds no conflict marker any more, so its file may be staged.
    #[must_use]
    pub const fn is_resolved(&self) -> bool {
        self.blocks.is_empty() && !self.damaged
    }
}

/// Which side of a conflict to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictChoice {
    /// The lines between `<<<<<<<` and `=======` (without the base).
    Current,
    /// The lines between `=======` and `>>>>>>>`.
    Incoming,
    /// The current lines followed by the incoming ones.
    Both,
}

/// One change of the text, in byte offsets (`old_end` before it, `new_end` after it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextChange {
    pub start: usize,
    pub old_end: usize,
    pub new_end: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Marker {
    Current,
    Base,
    Separator,
    Incoming,
}

/// The marker `line` consists of, with its label.
fn marker(line: &str) -> Option<(Marker, &str)> {
    let kind = match line.as_bytes().first()? {
        b'<' => Marker::Current,
        b'|' => Marker::Base,
        b'=' => Marker::Separator,
        b'>' => Marker::Incoming,
        _ => return None,
    };
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    let (run, label) = line.split_at_checked(MARKER_LEN)?;
    let first = run.chars().next()?;
    let is_marker = run.chars().all(|c| c == first) && (label.is_empty() || label.starts_with(' '));
    is_marker.then(|| (kind, label.trim()))
}

/// Whether any line of `text` is a conflict marker, also one that belongs to no block.
#[must_use]
pub fn has_conflict_marker(text: &str) -> bool {
    text.split_inclusive('\n')
        .any(|line| marker(line).is_some())
}

/// A block whose closing marker was not reached yet. Offsets are the starts of its marker lines
/// and of the lines after them.
struct OpenBlock<'a> {
    start: usize,
    current_start: usize,
    /// Start of the `|||||||` line and of the line after it.
    base: Option<(usize, usize)>,
    /// Start of the `=======` line and of the line after it.
    separator: Option<(usize, usize)>,
    current_label: &'a str,
    base_label: &'a str,
    /// A marker came twice or in the wrong place.
    broken: bool,
}

impl OpenBlock<'_> {
    fn close(self, incoming_end: usize, end: usize, label: &str) -> Option<ConflictBlock> {
        let (separator, incoming_start) = self.separator.filter(|_| !self.broken)?;
        Some(ConflictBlock {
            range: self.start..end,
            current: self.current_start..self.base.map_or(separator, |(line, _)| line),
            base: self.base.map(|(_, start)| start..separator),
            incoming: incoming_start..incoming_end,
            labels: ConflictLabels {
                current: self.current_label.to_owned(),
                base: self.base_label.to_owned(),
                incoming: label.to_owned(),
            },
        })
    }
}

/// Finds the conflict blocks of `text`. Reads every line: call it off the UI thread for a whole
/// file.
#[must_use]
pub fn scan_conflicts(text: &str) -> ConflictScan {
    let mut scan = ConflictScan::default();
    let mut open: Option<OpenBlock<'_>> = None;
    // How many blocks came before the first `<<<<<<<` that was never closed. If a `>>>>>>>`
    // without its own opening follows, the blocks since then were nested in that one.
    let mut unclosed: Option<usize> = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let Some((kind, label)) = marker(line) else {
            continue;
        };
        match (kind, open.as_mut()) {
            (Marker::Current, previous) => {
                if previous.is_some() {
                    scan.damaged = true;
                    unclosed.get_or_insert(scan.blocks.len());
                }
                open = Some(OpenBlock {
                    start,
                    current_start: offset,
                    base: None,
                    separator: None,
                    current_label: label,
                    base_label: "",
                    broken: false,
                });
            }
            (Marker::Base, Some(block)) => {
                block.broken |= block.base.is_some() || block.separator.is_some();
                block.base = Some((start, offset));
                block.base_label = label;
            }
            (Marker::Separator, Some(block)) => {
                block.broken |= block.separator.is_some();
                block.separator = Some((start, offset));
            }
            (Marker::Incoming, Some(_)) => {
                match open
                    .take()
                    .and_then(|block| block.close(start, offset, label))
                {
                    Some(block) => scan.blocks.push(block),
                    None => scan.damaged = true,
                }
            }
            (Marker::Incoming, None) => {
                scan.damaged = true;
                if let Some(first) = unclosed.take() {
                    scan.blocks.truncate(first);
                }
            }
            (Marker::Base, None) => scan.damaged = true,
            // Also a plain underline, for example of a heading.
            (Marker::Separator, None) => {}
        }
    }
    scan.damaged |= open.is_some();
    scan
}

/// The single conflict `text` consists of, from its first to its last byte.
#[must_use]
pub fn whole_conflict(text: &str) -> Option<ConflictBlock> {
    let scan = scan_conflicts(text);
    let mut blocks = scan.blocks.into_iter();
    match (blocks.next(), blocks.next()) {
        (Some(block), None) if !scan.damaged && block.range == (0..text.len()) => Some(block),
        _ => None,
    }
}

/// What `choice` puts in the place of the conflict `text` (one whole block), or `None` when
/// `text` is not exactly one complete conflict.
#[must_use]
pub fn resolve_conflict(text: &str, choice: ConflictChoice) -> Option<String> {
    let block = whole_conflict(text)?;
    let current = text.get(block.current)?;
    let incoming = text.get(block.incoming)?;
    let kept = match choice {
        ConflictChoice::Current => current.to_owned(),
        ConflictChoice::Incoming => incoming.to_owned(),
        ConflictChoice::Both => format!("{current}{incoming}"),
    };
    if text.ends_with('\n') {
        return Some(kept);
    }
    // The block ends the file without a line break: keep it that way.
    let kept = kept.strip_suffix('\n').unwrap_or(&kept);
    Some(kept.strip_suffix('\r').unwrap_or(kept).to_owned())
}

/// `replacement` with the line breaks of the conflict `text` it is for: `\r\n` when the block
/// uses them, and a final one exactly when the block has one (none for an empty replacement).
#[must_use]
pub fn fit_replacement(replacement: &str, text: &str) -> String {
    let normalized = replacement.replace("\r\n", "\n");
    let mut lines = normalized
        .strip_suffix('\n')
        .unwrap_or(&normalized)
        .to_owned();
    if !normalized.is_empty() && text.ends_with('\n') {
        lines.push('\n');
    }
    if text.contains("\r\n") {
        lines = lines.replace('\n', "\r\n");
    }
    lines
}

impl ConflictBlock {
    /// Follows a change of the text around or inside the block, until the next scan says where
    /// the block really is. Returns `false` when the change replaced the whole block.
    pub fn follow(&mut self, change: TextChange) -> bool {
        if change.start >= self.range.end {
            return true;
        }
        let whole = change.start <= self.range.start && change.old_end >= self.range.end;
        if whole {
            return false;
        }
        let map = |range: &Range<usize>| map_range(range, change);
        self.range = map(&self.range);
        self.current = map(&self.current);
        self.base = self.base.as_ref().map(map);
        self.incoming = map(&self.incoming);
        true
    }
}

fn map_range(range: &Range<usize>, change: TextChange) -> Range<usize> {
    let map = |offset: usize, inside: usize| {
        if offset >= change.old_end {
            offset - change.old_end + change.new_end
        } else if offset <= change.start {
            offset
        } else {
            inside
        }
    };
    let start = map(range.start, change.start);
    start..map(range.end, change.new_end).max(start)
}

#[cfg(test)]
mod tests;
