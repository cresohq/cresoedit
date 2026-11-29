//! Immutable snapshot types representing the visible terminal grid for UI rendering.

/// Zero-based cell coordinate inside a terminal viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TerminalCellPos {
    /// Viewport row (`0` = top visible row).
    pub row: u16,
    /// Viewport column (`0` = leftmost column).
    pub col: u16,
}

impl TerminalCellPos {
    /// Creates a cell position.
    #[must_use]
    pub const fn new(row: u16, col: u16) -> Self {
        Self { row, col }
    }

    /// Linearizes `(row, col)` for row-major ordering comparisons.
    #[must_use]
    pub fn linear_index(self, num_cols: u16) -> u32 {
        u32::from(self.row) * u32::from(num_cols) + u32::from(self.col)
    }
}

/// Inclusive linear text selection between two viewport cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TerminalSelectionRange {
    /// Where the selection began (mouse-down cell).
    pub anchor: TerminalCellPos,
    /// Where the selection currently ends (mouse-drag / mouse-up cell).
    pub head: TerminalCellPos,
}

impl TerminalSelectionRange {
    /// Creates a selection spanning `anchor` → `head`.
    #[must_use]
    pub const fn new(anchor: TerminalCellPos, head: TerminalCellPos) -> Self {
        Self { anchor, head }
    }

    /// Returns `true` when both endpoints sit on the same cell (empty selection).
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.anchor.row == self.head.row && self.anchor.col == self.head.col
    }

    /// Returns `(start, end)` in row-major order (inclusive on both ends when non-empty).
    #[must_use]
    pub fn normalized(self, num_cols: u16) -> (TerminalCellPos, TerminalCellPos) {
        if self.anchor.linear_index(num_cols) <= self.head.linear_index(num_cols) {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    /// Returns `true` when the character column `col` on viewport `row` lies inside this selection.
    #[must_use]
    pub fn contains_cell(self, row: u16, col: u16, num_cols: u16) -> bool {
        if self.is_empty() {
            return false;
        }
        let (start, end) = self.normalized(num_cols);
        let idx = TerminalCellPos::new(row, col).linear_index(num_cols);
        idx >= start.linear_index(num_cols) && idx <= end.linear_index(num_cols)
    }

    /// Inclusive start/end columns for a single viewport row, when that row intersects the selection.
    #[must_use]
    pub fn columns_for_row(self, row: u16, num_cols: u16) -> Option<(u16, u16)> {
        if self.is_empty() || num_cols == 0 {
            return None;
        }
        let (start, end) = self.normalized(num_cols);
        if row < start.row || row > end.row {
            return None;
        }
        let start_col = if row == start.row { start.col } else { 0 };
        let end_col = if row == end.row {
            end.col.min(num_cols.saturating_sub(1))
        } else {
            num_cols.saturating_sub(1)
        };
        if start_col > end_col {
            None
        } else {
            Some((start_col, end_col))
        }
    }
}

/// Foreground or background color of a terminal cell or styled span.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TerminalColor {
    /// Use the UI theme's default foreground or background color.
    #[default]
    Default,
    /// Standard or 256-color palette index (`0..=255`).
    Indexed(u8),
    /// 24-bit truecolor RGB value.
    Rgb(u8, u8, u8),
}

/// VT100 attributes that affect the appearance of the text itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TerminalTextStyle {
    /// Bold / bright intensity attribute.
    pub bold: bool,
    /// Italic attribute.
    pub italic: bool,
    /// Underline attribute.
    pub underline: bool,
}

/// A contiguous run of cells on a single row sharing identical visual styling.
///
/// Coalescing adjacent cells into spans allows GPU UI renderers to draw an entire
/// terminal row with a handful of text elements instead of per-cell nodes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSpan {
    /// UTF-8 text content of the span.
    pub text: String,
    /// Foreground color (before applying [`Self::inverse`]).
    pub fg: TerminalColor,
    /// Background color (before applying [`Self::inverse`]).
    pub bg: TerminalColor,
    /// Text attributes shared by the cells in this span.
    pub text_style: TerminalTextStyle,
    /// Inverse video attribute; renderers should swap resolved foreground and background colors.
    pub inverse: bool,
}

/// A single rendered row in a [`TerminalSnapshot`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TerminalRow {
    /// Styled spans ordered from left to right across the row.
    pub spans: Vec<TerminalSpan>,
}

impl TerminalRow {
    /// Concatenates all span text into a single plain string for the row.
    #[must_use]
    pub fn plain_text(&self) -> String {
        self.spans
            .iter()
            .map(|span| span.text.as_str())
            .collect::<String>()
    }
}

/// Point-in-time snapshot of the terminal viewport, cursor, and session state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSnapshot {
    /// Visible rows from top (`0`) to bottom (`num_rows - 1`).
    pub rows: Vec<TerminalRow>,
    /// Viewport height in character rows.
    pub num_rows: u16,
    /// Viewport width in character columns.
    pub num_cols: u16,
    /// Zero-based cursor row within the viewport.
    pub cursor_row: u16,
    /// Zero-based cursor column within the viewport.
    pub cursor_col: u16,
    /// Whether the cursor should be rendered on the current viewport.
    pub cursor_visible: bool,
    /// Window title set via OSC escape sequences, if any.
    pub title: String,
    /// Number of lines currently scrolled up into scrollback history (`0` = live bottom).
    pub scrollback_offset: usize,
    /// Whether the underlying shell process is still running.
    pub is_alive: bool,
    /// Monotonically increasing revision counter incremented on every visible state change.
    pub revision: u64,
}

impl TerminalSnapshot {
    /// Extracts the plain text covered by `selection` using inclusive cell endpoints.
    ///
    /// Trailing spaces on each selected line are trimmed. Returns an empty string when the
    /// selection is empty or outside the viewport.
    #[must_use]
    pub fn selected_text(&self, selection: TerminalSelectionRange) -> String {
        if selection.is_empty() || self.num_cols == 0 {
            return String::new();
        }
        let (start, end) = selection.normalized(self.num_cols);
        let mut lines = Vec::new();
        for row_idx in start.row..=end.row {
            let Some((col_start, col_end)) = selection.columns_for_row(row_idx, self.num_cols)
            else {
                continue;
            };
            let row_text = self
                .rows
                .get(usize::from(row_idx))
                .map_or_else(String::new, TerminalRow::plain_text);
            let chars: Vec<char> = row_text.chars().collect();
            let from = usize::from(col_start).min(chars.len());
            let to_exclusive = usize::from(col_end).saturating_add(1).min(chars.len());
            let slice = chars
                .get(from..to_exclusive)
                .map_or_default(|part| part.iter().collect::<String>());
            lines.push(slice.trim_end().to_owned());
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::{
        TerminalCellPos, TerminalColor, TerminalRow, TerminalSelectionRange, TerminalSnapshot,
        TerminalSpan, TerminalTextStyle,
    };

    fn span(text: &str) -> TerminalSpan {
        TerminalSpan {
            text: text.to_owned(),
            fg: TerminalColor::Default,
            bg: TerminalColor::Default,
            text_style: TerminalTextStyle::default(),
            inverse: false,
        }
    }

    fn snapshot(rows: &[&str], cols: u16) -> TerminalSnapshot {
        TerminalSnapshot {
            rows: rows
                .iter()
                .map(|text| TerminalRow {
                    spans: vec![span(text)],
                })
                .collect(),
            num_rows: u16::try_from(rows.len()).unwrap_or(0),
            num_cols: cols,
            cursor_row: 0,
            cursor_col: 0,
            cursor_visible: false,
            title: String::new(),
            scrollback_offset: 0,
            is_alive: true,
            revision: 1,
        }
    }

    #[test]
    fn selected_text_handles_single_and_multi_line_ranges() {
        let snap = snapshot(&["hello world", "second line", "third"], 20);
        let single =
            TerminalSelectionRange::new(TerminalCellPos::new(0, 0), TerminalCellPos::new(0, 4));
        assert_eq!(snap.selected_text(single), "hello");

        let multi =
            TerminalSelectionRange::new(TerminalCellPos::new(0, 6), TerminalCellPos::new(1, 5));
        assert_eq!(snap.selected_text(multi), "world\nsecond");

        let empty =
            TerminalSelectionRange::new(TerminalCellPos::new(0, 2), TerminalCellPos::new(0, 2));
        assert_eq!(snap.selected_text(empty), "");
    }

    #[test]
    fn selection_contains_and_columns_for_row_cover_normalized_range() {
        let range =
            TerminalSelectionRange::new(TerminalCellPos::new(1, 3), TerminalCellPos::new(0, 1));
        assert!(range.contains_cell(0, 1, 10));
        assert!(range.contains_cell(0, 9, 10));
        assert!(range.contains_cell(1, 0, 10));
        assert!(range.contains_cell(1, 3, 10));
        assert!(!range.contains_cell(0, 0, 10));
        assert!(!range.contains_cell(1, 4, 10));
        assert_eq!(range.columns_for_row(0, 10), Some((1, 9)));
        assert_eq!(range.columns_for_row(1, 10), Some((0, 3)));
        assert_eq!(range.columns_for_row(2, 10), None);
    }
}
