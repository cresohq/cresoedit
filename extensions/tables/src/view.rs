//! Short-lived view token. Sorting already changes the shared text itself.
use crate::{grid::Grid, table::Delimiter};
use creso_extension_api::editors::{Cell, Effect, Selection};
use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Serialize, Deserialize)]
struct Identity {
    hash: u64,
    occurrence: usize,
}
#[derive(Serialize, Deserialize)]
struct View {
    delimiter: u8,
    header: bool,
    filter: String,
    match_case: bool,
    first_col: usize,
    selection: Selection,
    cursor: Option<Identity>,
    anchor: Option<Identity>,
    top: Option<Identity>,
}

impl Grid {
    pub(crate) fn cell_text(&self, cell: Cell) -> Result<String, String> {
        let row = usize::try_from(cell.row).map_err(|e| e.to_string())?;
        if self.count() == 0 {
            return Ok(String::new());
        }
        let source = self.source(row).ok_or("Cell no longer visible")?;
        Ok(self.table.value(
            &self.rope,
            source,
            self.first_col + usize::from(cell.column),
        ))
    }

    fn fingerprint(&self, row: usize) -> u64 {
        let mut h = DefaultHasher::new();
        self.table.record_text(&self.rope, row).hash(&mut h);
        h.finish()
    }

    fn identity(&self, row: u64) -> Option<Identity> {
        let source = self.source(usize::try_from(row).ok()?)?;
        let hash = self.fingerprint(source);
        let occurrence = (0..source).filter(|&i| self.fingerprint(i) == hash).count();
        Some(Identity { hash, occurrence })
    }

    fn locate(&self, id: Option<&Identity>) -> Option<u64> {
        let Some(id) = id else {
            return (self.count() == 0).then_some(0);
        };
        let source = (0..self.table.row_count())
            .filter(|&i| self.fingerprint(i) == id.hash)
            .nth(id.occurrence)?;
        (0..self.count())
            .find(|&i| self.source(i) == Some(source))
            .map(|i| i as u64)
    }

    pub(crate) fn capture(&self, (selection, top): (Selection, u64)) -> Result<String, String> {
        serde_json::to_string(&View {
            delimiter: self.table.delimiter().byte(),
            header: self.header,
            filter: self.filter.clone(),
            match_case: self.match_case,
            first_col: self.first_col,
            selection,
            cursor: self.identity(selection.cursor.row),
            anchor: selection.anchor.and_then(|c| self.identity(c.row)),
            top: self.identity(top),
        })
        .map_err(|e| e.to_string())
    }

    pub(crate) fn resume(&mut self, token: &str) -> Result<(Effect, u64), String> {
        let view: View = serde_json::from_str(token).map_err(|e| e.to_string())?;
        let old = (self.table.delimiter(), self.header);
        let delimiter = Delimiter::ALL
            .into_iter()
            .find(|d| d.byte() == view.delimiter)
            .ok_or("Unknown delimiter")?;
        if delimiter != old.0 {
            self.parse(delimiter)?;
        }
        self.header = view.header;
        self.first_col = view.first_col;
        self.match_case = view.match_case;
        self.filter = view.filter;
        let mut effect = self.refresh();
        let mut selection = view.selection;
        let mapped = (|| {
            if self.first_col != view.first_col {
                return None;
            }
            selection.cursor.row = self.locate(view.cursor.as_ref())?;
            if let Some(anchor) = &mut selection.anchor {
                anchor.row = self.locate(view.anchor.as_ref())?;
            }
            self.locate(view.top.as_ref())
        })();
        if let Some(top) = mapped {
            effect.selection = Some(selection);
            return Ok((effect, top));
        }
        if delimiter != old.0 {
            self.parse(old.0)?;
        }
        self.header = old.1;
        self.first_col = 0;
        self.match_case = false;
        self.filter.clear();
        Ok((
            Effect {
                message: Some("Table view reset because the previous rows no longer match.".into()),
                ..self.refresh()
            },
            0,
        ))
    }
}
