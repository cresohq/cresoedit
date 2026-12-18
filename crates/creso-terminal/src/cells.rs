//! Where the cells of a terminal row's text sit on the grid.
//!
//! A row's text holds the contents of each cell, left to right, with the continuation cell of a
//! wide glyph left out. Most cells are one `char` one column wide. A wide glyph (CJK, most emoji)
//! covers two columns, and a glyph with combining marks is several `char`s in one cell.
//! [`CellLayout`] records only those cells, so the layout of a plain row is empty (no
//! allocation) and its `char` index is its column.

/// A cell whose text is not exactly one `char` one column wide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IrregularCell {
    /// Index of the cell's first `char` in the row text.
    first_char: usize,
    /// Number of `char`s in the cell.
    chars: usize,
    /// Columns the cell covers.
    width: usize,
}

/// Maps the `char`s of a row's text to grid columns.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CellLayout {
    /// Irregular cells, ordered by [`IrregularCell::first_char`].
    irregular: Vec<IrregularCell>,
}

/// One cell of a row's text and the columns it covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowCell<'a> {
    /// The cell's text (one glyph, possibly several `char`s).
    pub text: &'a str,
    /// First column of the cell.
    pub col: usize,
    /// Columns the cell covers (`2` for a wide glyph).
    pub width: usize,
}

impl CellLayout {
    /// Appends the next cell of a row built left to right: `chars` `char`s starting at
    /// `first_char`, covering `width` columns. Both counts are at least `1`.
    pub fn push_cell(&mut self, first_char: usize, chars: usize, width: usize) {
        let chars = chars.max(1);
        let width = width.max(1);
        if chars != 1 || width != 1 {
            self.irregular.push(IrregularCell {
                first_char,
                chars,
                width,
            });
        }
    }

    /// `true` when every `char` is one cell one column wide.
    #[must_use]
    pub const fn is_plain(&self) -> bool {
        self.irregular.is_empty()
    }

    /// First column and width of the cell that holds `char` number `index` of the row text.
    ///
    /// Past the end of the text every `char` counts as one column.
    #[must_use]
    pub fn cell_of_char(&self, index: usize) -> (usize, usize) {
        let mut chars_before = 0usize;
        let mut cols_before = 0usize;
        for cell in &self.irregular {
            if index < cell.first_char {
                break;
            }
            if index < cell.first_char.saturating_add(cell.chars) {
                let col = cell.first_char.saturating_sub(chars_before) + cols_before;
                return (col, cell.width);
            }
            chars_before += cell.chars;
            cols_before += cell.width;
        }
        (index.saturating_sub(chars_before) + cols_before, 1)
    }

    /// Inclusive first and last column covered by the `char`s `first..=last` of the row text.
    #[must_use]
    pub fn columns_of_chars(&self, first: usize, last: usize) -> (usize, usize) {
        let (start, _) = self.cell_of_char(first);
        let (last_col, width) = self.cell_of_char(last);
        (start, last_col + width.saturating_sub(1))
    }

    /// The cells of `text`, a part of the row text that starts at `char` number `first_char`
    /// on a cell boundary.
    #[must_use]
    pub fn cells<'a>(&'a self, text: &'a str, first_char: usize) -> Cells<'a> {
        let skip = self
            .irregular
            .partition_point(|cell| cell.first_char < first_char);
        Cells {
            rest: text,
            next_char: first_char,
            col: self.cell_of_char(first_char).0,
            irregular: self.irregular.get(skip..).unwrap_or_default(),
        }
    }
}

/// Iterator over the cells of a piece of row text (see [`CellLayout::cells`]).
#[derive(Debug, Clone)]
pub struct Cells<'a> {
    rest: &'a str,
    next_char: usize,
    col: usize,
    irregular: &'a [IrregularCell],
}

impl<'a> Iterator for Cells<'a> {
    type Item = RowCell<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }
        let (chars, width) = match self.irregular.split_first() {
            Some((cell, later)) if cell.first_char == self.next_char => {
                self.irregular = later;
                (cell.chars, cell.width)
            }
            _ => (1, 1),
        };
        let bytes = self
            .rest
            .char_indices()
            .nth(chars)
            .map_or(self.rest.len(), |(byte, _)| byte);
        let (text, rest) = self.rest.split_at_checked(bytes)?;
        self.rest = rest;
        let cell = RowCell {
            text,
            col: self.col,
            width,
        };
        self.col += width;
        self.next_char += chars;
        Some(cell)
    }
}

#[cfg(test)]
mod tests;
