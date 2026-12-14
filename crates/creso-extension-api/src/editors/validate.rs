//! Limits of layouts and row answers.

use super::{Layout, MAX_COLUMNS, MAX_ROWS, MAX_TOOLS, Rows, valid_text};

impl Layout {
    /// Checks the limits of this layout.
    ///
    /// # Errors
    /// Names the first broken rule.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self
            .recovery_format
            .as_deref()
            .is_some_and(|id| !crate::session::valid_name(id))
        {
            return Err("invalid recovery format");
        }
        if let Some(canvas) = &self.canvas {
            canvas.validate()?;
            if !self.columns.is_empty() {
                return Err("a canvas layout has no columns");
            }
        } else if self.columns.is_empty() || self.columns.len() > MAX_COLUMNS {
            return Err("a layout needs between 1 and 256 columns");
        }
        if self.toolbar.len() > MAX_TOOLS {
            return Err("too many toolbar items");
        }
        if self
            .columns
            .iter()
            .any(|column| column.width == 0 || !valid_text(&column.title))
        {
            return Err("invalid column");
        }
        let mut ids = std::collections::HashSet::new();
        if self.toolbar.iter().any(|tool| {
            tool.id.is_empty()
                || tool.label.trim().is_empty()
                || !valid_text(&tool.label)
                || !valid_text(&tool.id)
                || tool
                    .prompt
                    .as_ref()
                    .is_some_and(|prompt| !valid_text(&prompt.placeholder))
                || !ids.insert(tool.id.as_str())
        }) {
            return Err("invalid or duplicate toolbar item");
        }
        if self.status.as_deref().is_some_and(|text| !valid_text(text)) {
            return Err("invalid status text");
        }
        let mut shortcuts = std::collections::HashSet::new();
        if self
            .toolbar
            .iter()
            .filter_map(|tool| tool.prompt.as_ref()?.shortcut)
            .any(|shortcut| !shortcuts.insert(shortcut))
        {
            return Err("two toolbar items claim the same shortcut");
        }
        Ok(())
    }
}

impl Rows {
    /// Checks the limits of this answer to a request for `requested` rows.
    ///
    /// # Errors
    /// Names the first broken rule.
    pub fn validate(&self, requested: u32) -> Result<(), &'static str> {
        if self.rows.len() > requested as usize || self.rows.len() > MAX_ROWS {
            return Err("more rows than requested");
        }
        let valid = self.rows.iter().all(|row| {
            row.cells.len() <= MAX_COLUMNS
                && row.header.as_deref().is_none_or(valid_text)
                && row.cells.iter().all(|cell| {
                    valid_text(&cell.text) && cell.edit_text.as_deref().is_none_or(valid_text)
                })
        });
        if valid {
            Ok(())
        } else {
            Err("invalid row text")
        }
    }
}
