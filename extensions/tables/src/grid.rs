//! A mirror of the authoritative buffer, with an incremental record index.
use crate::table::{self, Delimiter, Table};
use creso_core::Rope;
use creso_extension_api::editors::{
    self, Align, CellText, Changed, Column, Effect, Layout, Prompt, Row, Rows, RowsParams,
    Shortcut, TextUpdate, Tool,
};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CellSource {
    Preview,
    Full,
}

pub(crate) struct Grid {
    pub(crate) cell_source: CellSource,
    pub(crate) rope: Rope,
    pub(crate) table: Table,
    pub(crate) revision: u64,
    pub(crate) header: bool,
    pub(crate) filter: String,
    pub(crate) match_case: bool,
    pub(crate) first_col: usize,
    filtered: Option<Vec<usize>>,
    hint: Option<Delimiter>,
    rebuilding: bool,
}

impl Grid {
    pub(crate) fn new(path: &Path) -> Result<Self, String> {
        let hint = table::path_delimiter(path);
        Ok(Self {
            cell_source: CellSource::Full,
            rope: Rope::new(),
            table: Table::parse_str("", hint.unwrap_or_default()).map_err(|e| e.to_string())?,
            revision: 0,
            header: false,
            filter: String::new(),
            match_case: false,
            first_col: 0,
            filtered: None,
            hint,
            rebuilding: true,
        })
    }

    pub(crate) fn update(&mut self, update: TextUpdate) -> Result<Effect, String> {
        if update.reset {
            self.rope = Rope::new();
            self.rebuilding = true;
        }
        let old_size = (self.table.row_count(), self.table.column_count());
        let mut touched = None;
        let single = update.edits.len() == 1;
        for edit in update.edits {
            let start = edit.range.start;
            let old_end = edit.range.end;
            if start > old_end || old_end > self.rope.len() {
                return Err("Invalid replacement range".into());
            }
            if single && !self.rebuilding {
                let index = self
                    .table
                    .records()
                    .partition_point(|record| record.start() <= start)
                    .saturating_sub(1);
                if self
                    .table
                    .record(index)
                    .is_some_and(|record| old_end <= record.content_end())
                    && !edit.text.contains(['\n', '\r', '"'])
                    && self.rope.try_slice(start..old_end).is_ok_and(|old| {
                        old.chunks().all(|chunk| !chunk.contains(['\n', '\r', '"']))
                    })
                {
                    touched = Some(index);
                }
            }
            self.rope
                .try_remove(edit.range)
                .map_err(|e| e.to_string())?;
            self.rope
                .try_insert(start, &edit.text)
                .map_err(|e| e.to_string())?;
            if !self.rebuilding
                && !self
                    .table
                    .patch(start, old_end, start + edit.text.len(), &self.rope)
            {
                self.rebuilding = true;
            }
        }
        if !update.last {
            return Ok(Effect::default());
        }
        let initial = self.revision == 0;
        let rebuild = self.rebuilding;
        if rebuild {
            let delimiter = if initial {
                table::detect_delimiter(&self.rope, self.hint)
            } else {
                self.table.delimiter()
            };
            self.parse(delimiter)?;
            if initial {
                self.header = table::detect_header(&self.table, &self.rope);
            }
        }
        self.revision = update.revision;
        if !rebuild
            && self.filtered.is_none()
            && old_size == (self.table.row_count(), self.table.column_count())
            && let Some(row) = touched
            && (!self.header || row > 0)
        {
            return Ok(Effect {
                changed: Changed::Rows {
                    start: row as u64,
                    count: 1,
                },
                ..Effect::default()
            });
        }
        Ok(self.refresh())
    }

    pub(crate) fn parse(&mut self, delimiter: Delimiter) -> Result<(), String> {
        let table = Table::parse(&self.rope, delimiter).map_err(|e| e.to_string())?;
        self.table = table;
        self.rebuilding = false;
        Ok(())
    }

    pub(crate) fn refresh(&mut self) -> Effect {
        let last = self.table.column_count().saturating_sub(1);
        self.first_col = self
            .first_col
            .min(last / editors::MAX_COLUMNS * editors::MAX_COLUMNS);
        self.filtered = (!self.filter.is_empty()).then(|| {
            let first = self.first_data();
            let mut shown: Vec<_> = (0..first).collect();
            shown.extend(table::filter_rows(
                &self.table,
                &self.rope,
                &self.filter,
                first,
            ));
            shown
        });
        Effect {
            layout: Some(self.layout()),
            changed: Changed::All,
            ..Effect::default()
        }
    }

    pub(crate) fn first_data(&self) -> usize {
        usize::from(self.header && self.table.row_count() > 0)
    }

    pub(crate) fn count(&self) -> usize {
        self.filtered
            .as_ref()
            .map_or_else(|| self.table.row_count(), Vec::len)
    }

    pub(crate) fn source(&self, index: usize) -> Option<usize> {
        self.filtered.as_ref().map_or_else(
            || (index < self.table.row_count()).then_some(index),
            |rows| rows.get(index).copied(),
        )
    }

    pub(crate) fn columns(&self) -> std::ops::Range<usize> {
        self.first_col
            ..(self.first_col + editors::MAX_COLUMNS).min(self.table.column_count().max(1))
    }

    pub(crate) fn layout(&self) -> Layout {
        let columns = self
            .columns()
            .map(|column| {
                let name = if self.header {
                    display(&self.table.value(&self.rope, 0, column))
                } else {
                    String::new()
                };
                Column {
                    title: if name.is_empty() {
                        format!("Column {}", column + 1)
                    } else {
                        name
                    },
                    width: 18,
                    align: Align::Start,
                    gap: 2,
                }
            })
            .collect();
        Layout {
            cell_text: true,
            preserve_view: true,
            columns,
            rows: self.count().max(1) as u64,
            row_header_width: 6,
            toolbar: self.tools(),
            status: Some(self.status()),
            ..Layout::default()
        }
    }

    fn status(&self) -> String {
        let total = self.table.column_count();
        let rows = format!("{} of {} rows", self.count(), self.table.row_count());
        if total > editors::MAX_COLUMNS {
            format!(
                "{rows}   ·   Columns {}–{} of {total}",
                self.first_col + 1,
                self.columns().end
            )
        } else {
            format!("{rows}   ·   {total} columns")
        }
    }

    fn tools(&self) -> Vec<Tool> {
        let mut tools = Vec::new();
        for (id, label) in [
            ("edit", "Edit"),
            ("header", "Header"),
            ("delimiter", self.table.delimiter().label()),
            ("asc", "Sort ↑"),
            ("desc", "Sort ↓"),
            ("row", "+ Row"),
            ("drop-row", "− Row"),
            ("column", "+ Column"),
            ("drop-column", "− Column"),
            ("filter", "Filter"),
            ("clear", "Clear Filter"),
            ("find", "Find"),
            ("case", "Match Case"),
            ("left", "‹ Columns"),
            ("right", "Columns ›"),
        ] {
            if (id == "left" && self.first_col == 0)
                || (id == "right" && self.columns().end == self.table.column_count().max(1))
            {
                continue;
            }
            let field = |placeholder: &str, shortcut| {
                Some(Prompt {
                    placeholder: placeholder.into(),
                    shortcut,
                    keep_open: id == "find",
                })
            };
            tools.push(Tool {
                id: id.into(),
                label: label.into(),
                tooltip: (id == "delimiter").then(|| "Choose the next delimiter".into()),
                toggled: match id {
                    "header" => self.header,
                    "case" => self.match_case,
                    "filter" => !self.filter.is_empty(),
                    _ => false,
                },
                disabled: id == "clear" && self.filter.is_empty(),
                prompt: match id {
                    "edit" => field("Cell value", Some(Shortcut::Edit)),
                    "find" => field("Find in visible rows", Some(Shortcut::Find)),
                    "filter" => field("Rows containing…", None),
                    _ => None,
                },
            });
        }
        tools
    }

    pub(crate) fn rows(&self, range: RowsParams) -> Rows {
        let start = usize::try_from(range.start).unwrap_or(usize::MAX);
        let count = usize::try_from(range.count)
            .unwrap_or(0)
            .min(editors::MAX_ROWS);
        let end = start.saturating_add(count).min(self.count().max(1));
        // Return a prefix for very wide rows. Even JSON control escapes fit the frame.
        let mut budget = creso_extension_api::session::MAX_LINE - 4096;
        let rows = (start..end)
            .map(|index| {
                let Some(row) = self.source(index) else {
                    return Row {
                        header: None,
                        cells: vec![],
                    };
                };
                let cells = self
                    .columns()
                    .map(|col| {
                        let mut cell =
                            CellText::plain(display(&self.table.value(&self.rope, row, col)));
                        cell.style.bold = row == 0 && self.header;
                        cell
                    })
                    .collect();
                Row {
                    header: Some((row + 1).to_string()),
                    cells,
                }
            })
            .take_while(|row| {
                let bytes = row
                    .cells
                    .iter()
                    .fold(64, |sum, cell| sum + 128 + 6 * cell.text.len());
                if bytes > budget {
                    return false;
                }
                budget -= bytes;
                true
            })
            .collect();
        Rows { rows }
    }
}

pub(crate) fn display(value: &str) -> String {
    if value.len() <= editors::MAX_TEXT {
        return value.replace(['\n', '\r'], " ");
    }
    let end = value.floor_char_boundary(editors::MAX_TEXT - "…".len());
    let mut text = value
        .get(..end)
        .unwrap_or_default()
        .replace(['\n', '\r'], " ");
    text.push('…');
    text
}
