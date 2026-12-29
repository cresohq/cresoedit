//! Workbook sessions live in this process. Only visible rows cross the editor protocol.
mod edit;
mod recovery;
mod tools;

use crate::{decode, grid::display, reply};
use creso_extension_api::{
    editors::{
        self, Cell, CellText, Changed, Column, Effect, Layout, Row, Rows, RowsParams, SaveParams,
        Selection, Style, Tone, method,
    },
    session::{Incoming, MAX_REPLY, Reply},
};
use creso_workbook::{SaveTarget, Session, Sheet, Workbook, WorkbookError, cellref};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::SystemTime,
};

const WIDTH: u32 = 256;

#[derive(Default)]
struct View {
    selection: Selection,
    first: u32,
    min_rows: u32,
    min_cols: u32,
    query: String,
    matches: Option<Vec<u32>>,
}

pub(crate) struct Book {
    full_cells: bool,
    recovery: bool,
    session: Session,
    active: usize,
    view: View,
    others: HashMap<usize, View>,
    overwrite: Option<DiskVersion>,
}

/// Bytes of `text` in JSON, without the quotes around it. A row of long cells would not fit an
/// answer if every byte counted as the longest escape.
fn json_len(text: &str) -> usize {
    text.bytes()
        .map(|byte| match byte {
            b'"' | b'\\' | b'\n' | b'\r' | b'\t' => 2,
            0..=0x1f => 6,
            _ => 1,
        })
        .sum()
}

impl Book {
    pub(crate) fn open(path: &Path, recovery: bool, full_cells: bool) -> Result<Self, String> {
        let book = Workbook::open(path).map_err(|e| e.to_string())?;
        let first = book
            .sheets()
            .iter()
            .position(|sheet| !sheet.hidden)
            .unwrap_or_default();
        let mut result = Self {
            full_cells,
            recovery,
            session: Session::new(book),
            active: first,
            view: View::default(),
            others: HashMap::new(),
            overwrite: None,
        };
        result.activate(first)?;
        Ok(result)
    }

    fn activate(&mut self, index: usize) -> Result<(), String> {
        if self.session.sheet(index).is_none() {
            let sheet = self
                .session
                .book()
                .load_sheet(index)
                .map_err(|e| e.to_string())?;
            self.session.insert_sheet(index, sheet);
        }
        if self.active != index {
            let mut view = self.others.remove(&index).unwrap_or_default();
            std::mem::swap(&mut self.view, &mut view);
            self.others.insert(self.active, view);
            self.active = index;
        }
        Ok(())
    }

    fn sheet(&self) -> Option<&Sheet> {
        self.session.sheet(self.active)
    }

    fn used_rows(&self) -> u32 {
        self.sheet().map_or(0, Sheet::row_count)
    }

    fn height(&self) -> u64 {
        self.view.matches.as_ref().map_or_else(
            || {
                u64::from(
                    (self.used_rows() + 1)
                        .max(self.view.min_rows)
                        .min(cellref::MAX_ROW + 1),
                )
            },
            |rows| rows.len() as u64,
        )
    }

    fn columns(&self) -> u32 {
        (self.sheet().map_or(0, Sheet::column_count) + 1)
            .max(self.view.min_cols)
            .clamp(8, cellref::MAX_COLUMN + 1)
    }

    fn width(&self) -> u32 {
        self.columns().saturating_sub(self.view.first).min(WIDTH)
    }

    fn source(&self, row: u64) -> Option<u32> {
        match &self.view.matches {
            Some(rows) => rows.get(usize::try_from(row).ok()?).copied(),
            None => (row < self.height())
                .then(|| u32::try_from(row).ok())
                .flatten(),
        }
    }

    fn address(&self, cell: Cell) -> Result<(u32, u32), String> {
        let column = u32::from(cell.column);
        if column >= self.width() {
            return Err("Column outside the current sheet".into());
        }
        Ok((
            self.source(cell.row).ok_or("No matching row")?,
            self.view.first + column,
        ))
    }

    fn status(&self) -> String {
        let mut parts = Vec::new();
        if let Some(reason) = self
            .session
            .read_only_reason()
            .or_else(|| self.sheet()?.read_only_reason())
        {
            parts.push(format!("Read only · {reason}"));
        }
        if self.session.results_may_be_stale() {
            parts.push("Formula results may be stale".into());
        }
        if let Some(rows) = &self.view.matches {
            parts.push(format!("{} matching rows", rows.len()));
        }
        if let Ok((row, col)) = self.address(self.view.selection.cursor) {
            let info = self.session.info(self.active, row, col);
            parts.push(cellref::cell_name(row, col));
            if let Some(note) = info.note {
                parts.push(note.into());
            }
            parts.push(display(&info.input));
        }
        let hidden = self.session.book().kept_unshown(self.sheet());
        if !hidden.is_empty() {
            parts.push(format!("Kept but not shown · {}", hidden.join(", ")));
        }
        display(&parts.join("   ·   "))
    }

    pub(crate) fn layout(&self) -> Layout {
        let columns = (self.view.first..self.view.first + self.width())
            .map(|col| {
                Column::new(cellref::column_name(col), 16)
                    .with_align(editors::Align::Start)
                    .with_gap(2)
            })
            .collect();
        let mut layout = Layout::new(self.height(), columns)
            .with_cell_text(true)
            .with_row_header_width(8)
            .with_dirty(self.session.is_dirty())
            .with_read_only(self.session.read_only_reason().is_some())
            .with_own_save_conflicts(true)
            .with_selection_events(true)
            .with_status(self.status())
            .with_toolbar(self.tools())
            .with_cursor(self.view.selection);
        layout.recovery_format = self.recovery.then(|| "workbook.v1".into());
        layout
    }

    fn refresh(&mut self) -> Effect {
        // Undo or clearing cells can remove the last page of columns.
        self.view.first = self.view.first.min((self.columns() - 1) / WIDTH * WIDTH);
        self.view.matches = if self.view.query.is_empty() {
            None
        } else {
            self.session
                .reader(self.active)
                .map(|reader| reader.filter_rows(&self.view.query))
        };
        if self.address(self.view.selection.cursor).is_err() {
            self.view.selection = Selection::default();
        } else if self
            .view
            .selection
            .anchor
            .is_some_and(|cell| self.address(cell).is_err())
        {
            self.view.selection.anchor = None;
        }
        Effect::new()
            .with_layout(self.layout())
            .with_dirty(self.session.is_dirty())
            .with_selection(self.view.selection)
            .with_changed(Changed::All)
    }

    fn cell(&self, row: u32, col: u32) -> CellText {
        let Some(value) = self.session.display(self.active, row, col) else {
            return CellText::plain("");
        };
        let look = value.look;
        let color = if look.error {
            Some(Tone::Danger)
        } else if look.stale {
            Some(Tone::Warning)
        } else if look.formula {
            Some(Tone::Accent)
        } else {
            None
        };
        let text = display(&value.text);
        let raw = self.session.info(self.active, row, col).input;
        let mut style = Style::new()
            .with_bold(look.bold)
            .with_italic(look.italic)
            .with_underline(look.underline);
        style.color = color;
        let mut cell = CellText::new(text).with_style(style);
        cell.edit_text = (raw != cell.text).then(|| display(&raw));
        cell
    }

    fn rows(&self, params: RowsParams) -> Rows {
        let mut budget = MAX_REPLY - 4096;
        let end = params
            .start
            .saturating_add(u64::from(params.count))
            .min(self.height());
        let rows = (params.start..end)
            .take(editors::MAX_ROWS)
            .filter_map(|index| self.source(index))
            .map(|r| {
                Row::new(
                    (self.view.first..self.view.first + self.width())
                        .map(|c| self.cell(r, c))
                        .collect(),
                )
                .with_header((r + 1).to_string())
            })
            .take_while(|row| {
                let bytes = row.cells.iter().fold(64, |sum, cell| {
                    let edit_text = cell.edit_text.as_deref().map_or(0, json_len);
                    sum + 160 + json_len(&cell.text) + edit_text
                });
                if bytes > budget {
                    return false;
                }
                budget -= bytes;
                true
            })
            .collect();
        Rows::new(rows)
    }

    fn save(&mut self, params: SaveParams) -> Result<Effect, String> {
        let path = self.session.path();
        let previous = self.overwrite.take();
        let target = match params.path.map(PathBuf::from) {
            Some(to) if to != *path && !same_file(&to, path) => {
                let extension = self.session.book().format().extension();
                if !to
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
                {
                    return Err(format!(
                        "Save this workbook with the .{extension} extension."
                    ));
                }
                SaveTarget::SaveAs {
                    path: to,
                    overwrite: true,
                }
            }
            _ if !self.session.is_dirty() => return Ok(Effect::default()),
            _ if previous == Some(DiskVersion::Missing) && stamp(path) == previous => {
                SaveTarget::SaveAs {
                    path: path.clone(),
                    overwrite: false,
                }
            }
            _ => SaveTarget::InPlace {
                overwrite: previous.is_some_and(|expected| stamp(path) == Some(expected)),
            },
        };
        let job = self.session.save_job().map_err(|e| e.to_string())?;
        match job.run(&target) {
            Ok(saved) => self.session.finish_save(&saved),
            Err(WorkbookError::Conflict) => {
                self.overwrite = stamp(path);
                return Err(match self.overwrite {
                    Some(DiskVersion::Missing) => "Workbook deleted on disk. Save again to recreate it or use Save As.",
                    Some(DiskVersion::Present(..)) => "Workbook changed on disk. Save again to replace that version or use Save As to keep both.",
                    None => "Cannot verify the workbook on disk. Use Save As to keep your changes.",
                }.into());
            }
            Err(error) => return Err(error.to_string()),
        }
        // The user may have moved the cursor during the write.
        let mut effect = self.refresh();
        effect.selection = None;
        Ok(effect)
    }

    pub(crate) fn request(&mut self, request: Incoming) -> Result<Reply, String> {
        match request.method.as_str() {
            method::CELL_TEXT => {
                let (r, c) = self.address(decode(request.params)?)?;
                let value = self.session.info(self.active, r, c).input;
                if value.len() > editors::MAX_CELL {
                    return Err("Cell exceeds 1 MiB".into());
                }
                reply(&value)
            }
            method::ROWS => reply(&self.rows(decode(request.params)?)),
            method::INPUT if self.recovery => reply(&self.record_input(decode(request.params)?)?),
            method::INPUT => reply(&self.input(decode(request.params)?)?),
            method::RESTORE if self.recovery => {
                self.restore(decode(request.params)?)?;
                reply(&self.layout())
            }
            method::SAVE => reply(&self.save(decode(request.params)?)?),
            method::RELOAD => {
                if self.session.is_dirty() {
                    return Err("Save the workbook or discard edits before reloading.".into());
                }
                *self = Self::open(self.session.path(), self.recovery, self.full_cells)?;
                reply(&self.layout())
            }
            _ => Err("Unsupported workbook method".into()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DiskVersion {
    Missing,
    Present(u64, SystemTime),
}

fn stamp(path: &Path) -> Option<DiskVersion> {
    match path.metadata() {
        Ok(meta) => Some(DiskVersion::Present(meta.len(), meta.modified().ok()?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(DiskVersion::Missing),
        Err(_) => None,
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    a.canonicalize()
        .is_ok_and(|path| b.canonicalize().is_ok_and(|other| other == path))
}
