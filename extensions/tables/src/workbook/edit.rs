use super::{Book, WIDTH};
use crate::table;
use creso_extension_api::{
    editors::{self, Cell, Effect, Input, InputParams, Selection},
    session::MAX_LINE,
};
use creso_workbook::{LookToggle, cellref};
use std::ops::RangeInclusive;

const MAX_CELLS: usize = 250_000;
const LIMIT: &str = "Selection too large. Try a smaller range.";
const FILTER: &str = "Clear the filter before this operation.";

struct Block {
    rows: RangeInclusive<u64>,
    cols: RangeInclusive<u32>,
}

impl Block {
    fn check(&self, len: usize) -> Result<(), String> {
        let count = (self.rows.end() - self.rows.start() + 1)
            * u64::from(self.cols.end() - self.cols.start() + 1);
        if count > MAX_CELLS as u64 || count.saturating_mul(len as u64) > MAX_LINE as u64 {
            return Err(LIMIT.into());
        }
        Ok(())
    }
}

impl Book {
    fn block(&self) -> Result<Block, String> {
        let cursor = self.view.selection.cursor;
        let anchor = self.view.selection.anchor.unwrap_or(cursor);
        let (_, a) = self.address(cursor)?;
        let (_, b) = self.address(anchor)?;
        Ok(Block {
            rows: cursor.row.min(anchor.row)..=cursor.row.max(anchor.row),
            cols: a.min(b)..=a.max(b),
        })
    }

    fn set(&mut self, values: &[(u32, u32, String)]) -> Result<(), String> {
        self.session
            .set_cells(self.active, values)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn fill(&mut self, block: &Block, value: &str) -> Result<(), String> {
        block.check(value.len())?;
        let mut edits = Vec::new();
        for index in block.rows.clone() {
            let row = self.source(index).ok_or("Missing row")?;
            for col in block.cols.clone() {
                if !value.is_empty()
                    || self
                        .sheet()
                        .is_some_and(|sheet| sheet.cell(row, col).is_some())
                {
                    edits.push((row, col, value.into()));
                }
            }
        }
        self.set(&edits)
    }

    fn paste(&mut self, text: &str) -> Result<(), String> {
        let block = self.block()?;
        let values = table::parse_clipboard(text);
        if let [row] = values.as_slice()
            && let [value] = row.as_slice()
        {
            return self.fill(&block, value);
        }
        if self.view.matches.is_some() {
            return Err(FILTER.into());
        }
        let mut edits = Vec::new();
        for (i, row) in values.into_iter().enumerate() {
            if edits.len() + row.len() > MAX_CELLS {
                return Err(LIMIT.into());
            }
            let r = u32::try_from(*block.rows.start() + i as u64).map_err(|_| LIMIT)?;
            for (j, value) in row.into_iter().enumerate() {
                let col = *block.cols.start() + u32::try_from(j).map_err(|_| LIMIT)?;
                if r > cellref::MAX_ROW || col > cellref::MAX_COLUMN {
                    return Err("Paste exceeds the worksheet bounds.".into());
                }
                edits.push((r, col, value));
            }
        }
        self.set(&edits)
    }

    fn copy(&mut self, cut: bool) -> Result<Effect, String> {
        let block = self.block()?;
        block.check(0)?;
        let mut values = Vec::new();
        let mut budget = MAX_LINE;
        for index in block.rows.clone() {
            let row = self.source(index).ok_or("Missing row")?;
            let mut cells = Vec::new();
            for col in block.cols.clone() {
                let value = self
                    .session
                    .display(self.active, row, col)
                    .unwrap_or_default()
                    .text;
                budget = budget.checked_sub(value.len()).ok_or(LIMIT)?;
                cells.push(value);
            }
            values.push(cells);
        }
        let text = table::block_to_tsv(&values);
        // Reserve room for the layout, status, and frame before mutating on Cut.
        if serde_json::to_vec(&text).map_err(|e| e.to_string())?.len() > MAX_LINE - 128 * 1024 {
            return Err(LIMIT.into());
        }
        let mut effect = if cut {
            self.fill(&block, "")?;
            self.refresh()
        } else {
            Effect::default()
        };
        effect.clipboard = Some(text);
        Ok(effect)
    }

    fn command(&mut self, id: &str) -> Result<(), String> {
        match id {
            "next" => return self.activate(self.active + 1),
            "prev" => return self.activate(self.active.saturating_sub(1)),
            "clear" => self.view.query.clear(),
            "left" => self.view.first = self.view.first.saturating_sub(WIDTH),
            "right" if self.view.first + WIDTH < self.columns() => self.view.first += WIDTH,
            _ if id.starts_with("sheet-") => {
                return self.activate(
                    id.trim_start_matches("sheet-")
                        .parse()
                        .map_err(|_| "Invalid sheet")?,
                );
            }
            _ => return self.change(id),
        }
        self.view.selection = Selection::default();
        Ok(())
    }

    fn change(&mut self, id: &str) -> Result<(), String> {
        if self.view.matches.is_some() {
            return Err(FILTER.into());
        }
        let (row, col) = self.address(self.view.selection.cursor)?;
        let block = self.block()?;
        let first = self
            .source(*block.rows.start())
            .ok_or("Missing first row")?;
        let last = self.source(*block.rows.end()).ok_or("Missing last row")?;
        let index = self.active;
        if matches!(id, "row" | "asc" | "desc") {
            let other = self
                .session
                .formula_check(index)
                .run()
                .map_err(|e| e.to_string())?;
            if id == "row" {
                if !self
                    .session
                    .insert_row(index, row, other)
                    .map_err(|e| e.to_string())?
                {
                    self.view.min_rows = row + 2;
                }
            } else {
                let rows = if first == last {
                    1..=self.used_rows().saturating_sub(1)
                } else {
                    first..=last
                };
                self.session
                    .sort_rows(index, rows, col, id == "desc", other)
                    .map_err(|e| e.to_string())?;
            }
            return Ok(());
        }
        block.check(0)?;
        let toggle = match id {
            "bold" => LookToggle::Bold,
            "italic" => LookToggle::Italic,
            "underline" => LookToggle::Underline,
            _ => return Err("Unknown command".into()),
        };
        self.session
            .toggle_look(index, first..=last, block.cols, toggle)
            .map_err(|e| e.to_string())
    }

    fn submit(&mut self, id: &str, text: String) -> Result<(), String> {
        match id {
            "edit" => {
                let (r, c) = self.address(self.view.selection.cursor)?;
                let current = self.session.info(self.active, r, c).input;
                if text.len() > editors::MAX_CELL {
                    return Err("Cell exceeds 1 MiB".into());
                }
                if !self.full_cells && !editors::valid_text(&current) {
                    return Err("Update CresoEdit to edit long or multiline values.".into());
                }
                if current != text {
                    self.set(&[(r, c, text)])?;
                }
            }
            "sheet" => {
                let sheets = self.session.book().sheets();
                let index = text
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .filter(|&i| i < sheets.len())
                    .or_else(|| {
                        sheets
                            .iter()
                            .position(|s| s.name.eq_ignore_ascii_case(text.trim()))
                    })
                    .ok_or("Sheet not found")?;
                self.activate(index)?;
            }
            "goto" => {
                let (r, c) = cellref::parse_cell(&text)
                    .filter(|&(r, c)| r <= cellref::MAX_ROW && c <= cellref::MAX_COLUMN)
                    .ok_or("Enter a valid address such as B3.")?;
                self.view.query.clear();
                self.view.first = c / WIDTH * WIDTH;
                self.view.min_rows = self.view.min_rows.max(r + 1);
                self.view.min_cols = self.view.min_cols.max(c + 1);
                self.view.selection = Selection {
                    cursor: Cell {
                        row: u64::from(r),
                        column: u16::try_from(c % WIDTH).unwrap_or_default(),
                    },
                    anchor: None,
                };
            }
            "filter" => {
                self.view.query = text;
                self.view.selection = Selection::default();
            }
            _ => return Err("Unknown prompt".into()),
        }
        Ok(())
    }

    pub(super) fn input(&mut self, params: InputParams) -> Result<Effect, String> {
        self.view.selection = params.selection;
        match params.input {
            Input::Click { .. } | Input::Select => {
                return Ok(Effect {
                    status: Some(self.status()),
                    ..Effect::default()
                });
            }
            Input::Submit { id, text, .. } => self.submit(&id, text)?,
            Input::Command { id } => self.command(&id)?,
            Input::Paste { text } => self.paste(&text)?,
            Input::Copy | Input::Cut => return self.copy(params.input == Input::Cut),
            Input::Key { key, .. } if matches!(key.as_str(), "delete" | "backspace") => {
                self.fill(&self.block()?, "")?;
            }
            Input::Undo | Input::Redo => {
                let sheet = if params.input == Input::Undo {
                    self.session.undo()
                } else {
                    self.session.redo()
                };
                if let Some(index) = sheet {
                    self.activate(index)?;
                }
            }
            Input::Key { key, modifiers } if key == "tab" => {
                let col = self.view.selection.cursor.column;
                let next = if modifiers.shift {
                    col.saturating_sub(1)
                } else {
                    col.saturating_add(1)
                };
                if u32::from(next) < self.width() {
                    self.view.selection.cursor.column = next;
                }
                self.view.selection.anchor = None;
                return Ok(Effect {
                    selection: Some(self.view.selection),
                    status: Some(self.status()),
                    ..Effect::default()
                });
            }
            _ => return Ok(Effect::default()),
        }
        Ok(self.refresh())
    }
}
