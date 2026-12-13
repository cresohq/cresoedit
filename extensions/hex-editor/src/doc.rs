//! An open file: its bytes, the cursor, and how they appear as grid rows.
//!
//! The grid has 16 hex columns (one per byte) and 16 character columns showing the same bytes.
//! The extension moves its own cursor (`own_navigation`): the host draws the cursor cell, and
//! the extension paints the selection, the search match and the byte under the cursor in the
//! other pane through cell styles, so a selection runs across rows like in a text editor.

use std::ops::Range;
use std::path::Path;

use creso_core::FileKind;
use creso_core::hex::{
    BYTES_PER_ROW, HexBuffer, HexCursor, HexError, HexPane, RowLayout, printable, row_count,
};
use creso_extension_api::editors::{
    Align, Cell, CellText, Changed, Column, Layout, Prompt, Row, Selection, Shortcut, Style, Tone,
    Tool,
};

/// Columns per pane.
const ROW: u16 = 16;

/// Tool ids.
pub(crate) mod tool {
    pub(crate) const FIND: &str = "find";
    pub(crate) const TEXT_MODE: &str = "text_mode";
    pub(crate) const MATCH_CASE: &str = "match_case";
    pub(crate) const GOTO: &str = "goto";
    pub(crate) const INSERT: &str = "insert";
    pub(crate) const RELOAD: &str = "reload";
    pub(crate) const DISCARD: &str = "discard";
    pub(crate) const CANCEL: &str = "cancel";
}

/// How Find reads its query.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SearchOptions {
    /// Queries are text (UTF-8 bytes) instead of hex bytes.
    pub(crate) text_mode: bool,
    /// Text queries compare letters with case.
    pub(crate) match_case: bool,
}

/// One open file.
pub(crate) struct HexDoc {
    pub(crate) recovery: bool,
    pub(crate) buffer: HexBuffer,
    pub(crate) cursor: HexCursor,
    /// Typing inserts bytes instead of overwriting them.
    pub(crate) insert: bool,
    pub(crate) search: SearchOptions,
    /// The last match and the buffer revision it was found in.
    pub(crate) found: Option<(Range<u64>, u64)>,
    /// The last save in place failed because the file changed on disk: the next one replaces it.
    pub(crate) overwrite_next: Option<creso_core::hex::Stamp>,
    /// Only a separate confirmation can discard unsaved edits.
    pub(crate) confirm_reload: bool,
}

impl HexDoc {
    /// Opens `path` (only its size is read).
    pub(crate) fn open(path: &Path) -> Result<Self, HexError> {
        Ok(Self::with_buffer(HexBuffer::open(path)?))
    }

    pub(crate) fn with_buffer(buffer: HexBuffer) -> Self {
        Self {
            recovery: false,
            buffer,
            cursor: HexCursor::default(),
            insert: false,
            search: SearchOptions::default(),
            found: None,
            overwrite_next: None,
            confirm_reload: false,
        }
    }

    pub(crate) fn len(&self) -> u64 {
        self.buffer.len()
    }

    /// Continues with a freshly opened buffer of the same file; the cursor stays where it was.
    pub(crate) fn replace_buffer(&mut self, buffer: HexBuffer) {
        self.buffer = buffer;
        self.cursor.anchor = None;
        self.cursor.clamp(self.buffer.len());
        self.found = None;
        self.overwrite_next = None;
        self.confirm_reload = false;
    }

    /// The whole layout: size, columns, tools, status and cursor.
    pub(crate) fn layout(&self) -> Layout {
        let digits = RowLayout::for_len(self.len()).digits();
        Layout {
            recovery_format: self.recovery.then(|| "hex.v1".into()),
            rows: row_count(self.len()),
            columns: columns(),
            row_header_width: u16::try_from(digits).unwrap_or(16),
            toolbar: self.toolbar(),
            status: Some(self.status()),
            cursor: self.selection(),
            dirty: self.buffer.is_dirty(),
            own_navigation: true,
            own_save_conflicts: true,
            read_only: false,
            selection_events: false,
        }
    }

    fn toolbar(&self) -> Vec<Tool> {
        if self.confirm_reload {
            return vec![
                toggle(tool::CANCEL, "Cancel", "Keep your edits", false, false),
                toggle(
                    tool::DISCARD,
                    "Discard Edits and Reload",
                    "Replace your edits with the file on disk",
                    false,
                    false,
                ),
            ];
        }
        let find_placeholder = if self.search.text_mode {
            "Find text"
        } else {
            "Find bytes, for example DE AD BE EF"
        };
        let mut tools = vec![
            Tool {
                id: tool::FIND.into(),
                label: "Find".into(),
                tooltip: Some("Search bytes or text (Enter: next, Shift+Enter: previous)".into()),
                toggled: false,
                disabled: false,
                prompt: Some(Prompt {
                    placeholder: find_placeholder.into(),
                    shortcut: Some(Shortcut::Find),
                    keep_open: true,
                }),
            },
            toggle(
                tool::TEXT_MODE,
                "Text",
                "Search text instead of hex bytes",
                self.search.text_mode,
                false,
            ),
            toggle(
                tool::MATCH_CASE,
                "Aa",
                "Match case in text searches",
                self.search.match_case,
                !self.search.text_mode,
            ),
            Tool {
                id: tool::GOTO.into(),
                label: "Go to Offset".into(),
                tooltip: Some("Jump to a decimal or hex (0x…) offset".into()),
                toggled: false,
                disabled: false,
                prompt: Some(Prompt {
                    placeholder: "Offset, for example 4096 or 0x1000".into(),
                    shortcut: Some(Shortcut::GoTo),
                    keep_open: false,
                }),
            },
            toggle(
                tool::INSERT,
                "Insert",
                "Typing inserts bytes instead of overwriting them (Insert key)",
                self.insert,
                false,
            ),
        ];
        if self.buffer.is_dirty() {
            tools.push(toggle(
                tool::RELOAD,
                "Reload…",
                "Reload from disk after confirmation",
                false,
                false,
            ));
        }
        tools
    }

    /// `Offset 0x1F (31) · 2.0 KB`, or the selected range instead of the offset.
    pub(crate) fn status(&self) -> String {
        let len = self.len();
        let offset = self.cursor.offset;
        let mut text = self.cursor.selection(len).map_or_else(
            || format!("Offset 0x{offset:X} ({offset})"),
            |range| {
                let count = range.end - range.start;
                let unit = if count == 1 { "byte" } else { "bytes" };
                format!(
                    "0x{:X}–0x{:X} · {count} {unit} selected",
                    range.start,
                    range.end - 1
                )
            },
        );
        text.push_str(" · ");
        text.push_str(&FileKind::format_byte_size(len));
        text
    }

    /// The cursor as the host draws it: the cell of its byte in the pane that types. The
    /// selection is painted through cell styles, so the host gets no anchor.
    pub(crate) fn selection(&self) -> Selection {
        Selection {
            cursor: cell_of(self.cursor.offset, self.cursor.pane),
            anchor: None,
        }
    }

    /// The match, if the bytes did not change since it was found.
    pub(crate) fn current_match(&self) -> Option<Range<u64>> {
        self.found
            .as_ref()
            .filter(|(_, revision)| *revision == self.buffer.revision())
            .map(|(range, _)| range.clone())
    }

    /// Rows whose styles depend on the cursor, the selection or the match right now.
    pub(crate) fn marked_rows(&self) -> Range<u64> {
        let len = self.len();
        let cursor_row = self.cursor.offset / BYTES_PER_ROW;
        let mut rows = cursor_row..cursor_row + 1;
        for range in [self.cursor.selection(len), self.current_match()]
            .into_iter()
            .flatten()
        {
            rows.start = rows.start.min(range.start / BYTES_PER_ROW);
            rows.end = rows.end.max((range.end - 1) / BYTES_PER_ROW + 1);
        }
        rows
    }

    /// Reads rows `start..start + count` (as many as exist).
    pub(crate) fn rows(&self, start: u64, count: u32) -> Result<Vec<Row>, HexError> {
        let len = self.len();
        let total = row_count(len);
        let end = start.saturating_add(u64::from(count)).min(total);
        if start >= end {
            return Ok(Vec::new());
        }
        let first = start * BYTES_PER_ROW;
        let last = (end * BYTES_PER_ROW).min(len);
        let mut bytes = vec![0; usize::try_from(last.saturating_sub(first)).unwrap_or(0)];
        if !bytes.is_empty() {
            self.buffer.snapshot().read(first, &mut bytes)?;
        }
        let digits = RowLayout::for_len(len).digits();
        let marks = Marks {
            selection: self.cursor.selection(len),
            found: self.current_match(),
            twin: (self.cursor.offset < len).then_some((self.cursor.offset, self.cursor.pane)),
        };
        Ok((start..end)
            .map(|row| {
                let offset = row * BYTES_PER_ROW;
                let from = usize::try_from(offset - first).unwrap_or(usize::MAX);
                let part = bytes
                    .get(from..from.saturating_add(ROW.into()).min(bytes.len()))
                    .unwrap_or_default();
                Row {
                    header: Some(format!("{offset:0digits$X}")),
                    cells: row_cells(offset, part, &marks),
                }
            })
            .collect())
    }
}

/// What the rows highlight.
struct Marks {
    selection: Option<Range<u64>>,
    found: Option<Range<u64>>,
    /// The byte under the cursor and the pane it types in: underlined in the other pane.
    twin: Option<(u64, HexPane)>,
}

fn row_cells(offset: u64, bytes: &[u8], marks: &Marks) -> Vec<CellText> {
    let style = |at: u64, pane: HexPane, dim: bool| {
        let background = if marks.selection.as_ref().is_some_and(|r| r.contains(&at)) {
            Some(Tone::Accent)
        } else if marks.found.as_ref().is_some_and(|r| r.contains(&at)) {
            Some(Tone::Highlight)
        } else {
            None
        };
        Style {
            underline: marks
                .twin
                .is_some_and(|(twin, typing)| twin == at && typing != pane),
            color: dim.then_some(Tone::Muted),
            background,
            ..Style::default()
        }
    };
    let hex = bytes.iter().zip(offset..).map(|(&byte, at)| CellText {
        edit_text: None,
        text: format!("{byte:02X}"),
        style: style(at, HexPane::Hex, byte == 0),
    });
    let text = bytes.iter().zip(offset..).map(|(&byte, at)| {
        let shown = printable(byte);
        CellText {
            edit_text: None,
            text: shown.to_string(),
            style: style(at, HexPane::Text, shown == '.' && byte != b'.'),
        }
    });
    // A short last row leaves the missing hex cells empty so the characters stay aligned.
    let padding = (bytes.len()..usize::from(ROW)).map(|_| CellText::plain(""));
    hex.chain(padding).chain(text).collect()
}

fn columns() -> Vec<Column> {
    let hex = (0..ROW).map(|index| Column {
        title: format!("{index:02X}"),
        width: 2,
        align: Align::Start,
        // A wider gap after the eighth byte and before the characters.
        gap: if index == ROW / 2 - 1 || index == ROW - 1 {
            2
        } else {
            1
        },
    });
    let text = (0..ROW).map(|index| Column {
        title: format!("{index:X}"),
        width: 1,
        align: Align::Start,
        gap: 0,
    });
    hex.chain(text).collect()
}

fn toggle(id: &str, label: &str, tooltip: &str, toggled: bool, disabled: bool) -> Tool {
    Tool {
        id: id.into(),
        label: label.into(),
        tooltip: Some(tooltip.into()),
        toggled,
        disabled,
        prompt: None,
    }
}

/// The cell of byte `offset` in `pane`.
pub(crate) fn cell_of(offset: u64, pane: HexPane) -> Cell {
    let index = u16::try_from(offset % BYTES_PER_ROW).unwrap_or(0);
    Cell {
        row: offset / BYTES_PER_ROW,
        column: match pane {
            HexPane::Hex => index,
            HexPane::Text => ROW + index,
        },
    }
}

/// The byte and pane of `cell`, with the offset kept inside a buffer of `len` bytes (the
/// append position `len` included).
pub(crate) fn offset_of(cell: Cell, len: u64) -> (u64, HexPane) {
    let pane = if cell.column >= ROW {
        HexPane::Text
    } else {
        HexPane::Hex
    };
    let index = u64::from(cell.column % ROW);
    let offset = cell
        .row
        .saturating_mul(BYTES_PER_ROW)
        .saturating_add(index)
        .min(len);
    (offset, pane)
}

/// Rows `rows` as a change for the host.
pub(crate) const fn changed_rows(rows: Range<u64>) -> Changed {
    Changed::Rows {
        start: rows.start,
        count: rows.end.saturating_sub(rows.start),
    }
}
