//! Generate one host transaction per operation, using source rows even under a filter.
use crate::grid::Grid;
use crate::table::{self, CellChanges, Delimiter, SortOrder, TextEdit};
use creso_extension_api::editors::{
    Cell, Changed, Effect, Input, InputParams, MAX_COLUMNS, Replacement, Selection, Transaction,
};
use std::ops::Range;

struct Block {
    rows: Range<usize>,
    columns: Range<usize>,
}

impl Block {
    fn check_size(&self, value_bytes: usize) -> Result<(), String> {
        let cells = self.rows.len().saturating_mul(self.columns.len());
        if cells > 256 * 1024
            || cells.saturating_mul(value_bytes) > creso_extension_api::editors::transfer::LIMIT
        {
            return Err("Selection too large. Try a smaller block of cells.".into());
        }
        Ok(())
    }

    fn new(selection: Selection, count: usize, columns: Range<usize>) -> Self {
        let start = selection.cursor;
        let end = selection.anchor.unwrap_or(start);
        let row = |cell: Cell| {
            usize::try_from(cell.row)
                .unwrap_or(usize::MAX)
                .min(count.saturating_sub(1))
        };
        let col = |cell: Cell| (columns.start + usize::from(cell.column)).min(columns.end - 1);
        Self {
            rows: row(start).min(row(end))..row(start).max(row(end)) + 1,
            columns: col(start).min(col(end))..col(start).max(col(end)) + 1,
        }
    }
}

fn select(row: usize, column: usize) -> Selection {
    Selection {
        cursor: Cell {
            row: row as u64,
            column: u16::try_from(column).unwrap_or_default(),
        },
        anchor: None,
    }
}

impl Grid {
    /// Keep the host cursor relative to the displayed page. All edits use source columns.
    fn reveal(&mut self, row: usize, col: usize) -> Effect {
        let first = col / MAX_COLUMNS * MAX_COLUMNS;
        let mut effect = Effect::default();
        if self.first_col != first {
            self.first_col = first;
            effect.layout = Some(self.layout());
            effect.changed = Changed::All;
        }
        effect.selection = Some(select(row, col - first));
        effect
    }

    fn propose(&self, edits: Vec<TextEdit>) -> Effect {
        let transaction = (!edits.is_empty()).then(|| Transaction {
            revision: self.revision,
            edits: edits
                .into_iter()
                .map(|edit| Replacement {
                    range: edit.range,
                    text: edit.text,
                })
                .collect(),
        });
        Effect {
            transaction,
            ..Effect::default()
        }
    }

    fn fill(&self, block: &Block, value: &str) -> Result<Effect, String> {
        block.check_size(value.len())?;
        let mut changes = CellChanges::new();
        for index in block.rows.clone() {
            if let Some(record) = self.source(index) {
                for column in block.columns.clone() {
                    changes
                        .entry(record)
                        .or_default()
                        .insert(column, value.into());
                }
            }
        }
        Ok(self.propose(table::set_cells(&self.table, &self.rope, &changes)))
    }

    fn paste(&self, block: &Block, text: &str) -> Result<Effect, String> {
        let values = table::parse_clipboard(text);
        if let [row] = values.as_slice()
            && let [value] = row.as_slice()
            && self.count() > 0
        {
            return self.fill(block, value);
        }
        let mut changes = CellChanges::new();
        for (offset, row) in values.into_iter().enumerate() {
            let index = block.rows.start + offset;
            let source = if self.filter.is_empty() {
                index
            } else {
                self.source(index)
                    .ok_or("Clear the filter before appending rows.")?
            };
            if row.len() > 256 * 1024 {
                return Err("Paste a smaller block of cells.".into());
            }
            changes.entry(source).or_default().extend(
                row.into_iter()
                    .enumerate()
                    .map(|(col, value)| (block.columns.start + col, value)),
            );
        }
        Ok(self.propose(table::set_cells(&self.table, &self.rope, &changes)))
    }

    fn command(
        &mut self,
        id: &str,
        block: &Block,
        row: usize,
        col: usize,
    ) -> Result<Effect, String> {
        let source = self.source(row);
        let edits = match id {
            "asc" | "desc" => {
                let first = self.first_data();
                let direction = if id == "asc" {
                    SortOrder::Ascending
                } else {
                    SortOrder::Descending
                };
                let order = table::sort_permutation(&self.table, &self.rope, col, direction, first);
                if order.iter().copied().eq(first..self.table.row_count()) {
                    return Ok(Effect::default());
                }
                vec![
                    table::sort_rows(&self.table, &self.rope, &order, first)
                        .ok_or("Cannot sort these rows without changing data.")?,
                ]
            }
            "row" => table::insert_rows(
                &self.table,
                &self.rope,
                source.map_or_else(|| self.table.row_count(), |r| r + 1),
                1,
            ),
            "drop-row" => {
                let records: Vec<_> = block
                    .rows
                    .clone()
                    .filter_map(|index| self.source(index))
                    .collect();
                table::delete_rows(&self.table, &self.rope, &records)
            }
            "left" if self.first_col > 0 => return Ok(self.reveal(row, self.first_col - 1)),
            "right" if self.columns().end < self.table.column_count() => {
                return Ok(self.reveal(row, self.columns().end));
            }
            "column" => table::insert_column(&self.table, &self.rope, col + 1),
            "drop-column" => table::delete_columns(&self.table, &self.rope, block.columns.clone()),
            _ => {
                match id {
                    "header" => self.header = !self.header,
                    "clear" => self.filter.clear(),
                    "case" => self.match_case = !self.match_case,
                    "delimiter" => {
                        let next = match self.table.delimiter() {
                            Delimiter::Comma => Delimiter::Semicolon,
                            Delimiter::Semicolon => Delimiter::Tab,
                            Delimiter::Tab => Delimiter::Pipe,
                            Delimiter::Pipe => Delimiter::Comma,
                        };
                        self.parse(next)?;
                    }
                    _ => return Err("Unknown or unavailable table command".into()),
                }
                return Ok(self.refresh());
            }
        };
        Ok(self.propose(edits))
    }

    pub(crate) fn input(&mut self, params: InputParams) -> Result<Effect, String> {
        let cursor = params.selection.cursor;
        let row = usize::try_from(cursor.row).map_err(|e| e.to_string())?;
        let col = self.first_col + usize::from(cursor.column);
        if row >= self.count().max(1) || !self.columns().contains(&col) {
            return Err("Selection is outside the current table.".into());
        }
        let block = Block::new(params.selection, self.count(), self.columns());
        let effect = match params.input {
            Input::Submit {
                id,
                text,
                backwards,
            } if id == "find" => {
                let rows: Vec<_> = (0..self.count()).filter_map(|i| self.source(i)).collect();
                let found = table::find_cell(
                    &self.table,
                    &self.rope,
                    &text,
                    self.match_case,
                    &rows,
                    (row, col),
                    !backwards,
                );
                let result = found.map_or_else(Effect::default, |(r, c)| self.reveal(r, c));
                Effect {
                    prompt_message: Some(if found.is_some() {
                        String::new()
                    } else {
                        "No results".into()
                    }),
                    ..result
                }
            }
            Input::Submit { id, text, .. } if id == "filter" => {
                self.filter = text;
                Effect {
                    selection: Some(Selection::default()),
                    ..self.refresh()
                }
            }
            Input::Submit { id, text, .. } if id == "edit" => {
                let record = if self.filter.is_empty() {
                    row
                } else {
                    self.source(row).ok_or("Clear the filter before editing.")?
                };
                if text.len() > creso_extension_api::editors::MAX_CELL {
                    return Err("Cell exceeds 1 MiB".into());
                }
                if self.cell_source == crate::grid::CellSource::Preview
                    && !creso_extension_api::editors::valid_text(
                        &self.table.value(&self.rope, record, col),
                    )
                {
                    return Err("Update CresoEdit to edit long or multiline values.".into());
                }
                let changes = CellChanges::from([(record, [(col, text)].into())]);
                self.propose(table::set_cells(&self.table, &self.rope, &changes))
            }
            Input::Command { id } => return self.command(&id, &block, row, col),
            Input::Copy | Input::Cut => {
                block.check_size(0)?;
                let values: Vec<Vec<_>> = block
                    .rows
                    .clone()
                    .filter_map(|index| self.source(index))
                    .map(|r| {
                        block
                            .columns
                            .clone()
                            .map(|c| self.table.value(&self.rope, r, c))
                            .collect()
                    })
                    .collect();
                let mut effect = if params.input == Input::Cut {
                    self.fill(&block, "")?
                } else {
                    Effect::default()
                };
                effect.clipboard = Some(table::block_to_tsv(&values));
                effect
            }
            Input::Paste { text } => return self.paste(&block, &text),
            Input::Key { key, .. } if matches!(key.as_str(), "delete" | "backspace") => {
                self.fill(&block, "")?
            }
            Input::Key { key, modifiers } if key == "tab" => {
                let width = self.table.column_count().max(1);
                let current = row * width + col;
                let next = if modifiers.shift {
                    current.saturating_sub(1)
                } else {
                    (current + 1).min(self.count().max(1) * width - 1)
                };
                self.reveal(next / width, next % width)
            }
            _ => Effect::default(),
        };
        Ok(effect)
    }
}
