//! The `browse` editor: a read-only grid of one table. A toolbar button, or a panel through the
//! host, switches the table with `Input::Command { id: "table:<name>" }`.

use creso_extension_api::editors::{
    Align, CellText, Changed, Column, Effect, Input, InputParams, Layout, Row, Rows, RowsParams,
    Tool, method,
};
use std::collections::HashMap;

use creso_extension_api::session::{Handle, Incoming, Reply};

use crate::tables;

/// An open `.browse` tab.
#[derive(Debug)]
pub(crate) struct Grid {
    pub(crate) table: &'static str,
}

impl Default for Grid {
    fn default() -> Self {
        Self {
            table: tables::NAMES[0],
        }
    }
}

impl Grid {
    pub(crate) fn layout(&self) -> Layout {
        let columns = tables::columns(self.table)
            .unwrap_or_default()
            .iter()
            .map(|(title, width)| {
                Column::new(*title, *width)
                    .with_align(Align::Start)
                    .with_gap(2)
            })
            .collect();
        let toolbar: Vec<Tool> = tables::NAMES
            .iter()
            .map(|name| {
                Tool::new(format!("table:{name}"), *name)
                    .with_tooltip(format!("Show the {name} table"))
                    .with_toggled(*name == self.table)
            })
            .collect();
        Layout::new(tables::count(self.table), columns)
            .with_row_header_width(8)
            .with_toolbar(toolbar)
            .with_status(format!(
                "{}: {} rows",
                self.table,
                tables::count(self.table)
            ))
            .with_read_only(true)
    }

    pub(crate) fn rows(&self, params: &RowsParams) -> Rows {
        let start = params.start;
        let rows = (start..start.saturating_add(u64::from(params.count)))
            .map_while(|index| {
                let cells = tables::row(self.table, index)?;
                Some(
                    Row::new(cells.into_iter().map(CellText::plain).collect())
                        .with_header((index + 1).to_string()),
                )
            })
            .collect();
        Rows::new(rows)
    }

    pub(crate) fn input(&mut self, params: &InputParams) -> Effect {
        let Input::Command { id, .. } = &params.input else {
            return Effect::default();
        };
        let Some(table) = id
            .strip_prefix("table:")
            .and_then(|name| tables::NAMES.iter().find(|known| **known == name))
        else {
            return Effect::default();
        };
        self.table = table;
        let layout = self.layout();
        let mut effect = Effect::new().with_changed(Changed::All);
        effect.status.clone_from(&layout.status);
        effect.with_layout(layout)
    }
}

fn reply<T: serde::Serialize>(value: &T) -> Reply {
    serde_json::to_value(value).map_or_else(|error| Reply::Error(error.to_string()), Reply::Value)
}

fn parse<T: serde::de::DeserializeOwned>(request: &Incoming) -> Result<T, Reply> {
    serde_json::from_value(request.params.clone()).map_err(|error| Reply::Error(error.to_string()))
}

/// Answers an `editor.*` request of the tab `handle`; `None` for other methods.
pub(crate) fn handle(
    grids: &mut HashMap<Handle, Grid>,
    handle: Handle,
    request: &Incoming,
) -> Option<Reply> {
    if !request.method.starts_with("editor.") {
        return None;
    }
    if request.method == method::OPEN {
        let grid = grids.entry(handle).or_default();
        return Some(reply(&grid.layout()));
    }
    let Some(grid) = grids.get_mut(&handle) else {
        return Some(Reply::Error("This file is not open".into()));
    };
    Some(match request.method.as_str() {
        method::RELOAD => reply(&grid.layout()),
        method::ROWS => {
            parse(request).map_or_else(|error| error, |params| reply(&grid.rows(&params)))
        }
        method::INPUT => {
            parse(request).map_or_else(|error| error, |params| reply(&grid.input(&params)))
        }
        method::SAVE => reply(&Effect::default()),
        other => Reply::Error(format!("Unknown method {other}")),
    })
}
