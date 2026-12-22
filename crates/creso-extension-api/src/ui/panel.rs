//! Panels: a sidebar view with a header, a searchable list, a detail section and a form, all
//! drawn by the host from a bounded data model (`kind = "panel"`).
//!
//! The extension answers [`super::method::RENDER`] with a [`PanelModel`] (everything except the
//! rows). The host asks for the rows that are visible with [`super::method::PANEL_ROWS`], page
//! by page, and reports row selections, header actions and form submissions with
//! [`super::method::PANEL_EVENT`]. The answer is an [`super::Activation`]; with `refresh` the
//! host renders the panel and fetches its visible rows again. Hidden panels receive nothing.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::dialog;

/// Most header actions.
pub const MAX_ACTIONS: usize = 8;
/// Most rows in one page.
pub const MAX_PAGE: usize = 100;
/// Most rows in a list.
pub const MAX_ROWS: usize = 1_000_000;
/// Most key-value rows in a detail section.
pub const MAX_DETAIL_ROWS: usize = 64;
/// Longest detail text in bytes.
pub const MAX_DETAIL_TEXT: usize = 8 * 1024;
/// Longest search query in bytes.
pub const MAX_QUERY: usize = 256;
/// Longest key-value value in bytes.
pub const MAX_VALUE: usize = 1024;
/// Most columns in a detail table.
pub const MAX_TABLE_COLUMNS: usize = 16;
/// Most rows in a detail table.
pub const MAX_TABLE_ROWS: usize = 100;
/// Longest table cell or column title in bytes.
pub const MAX_TABLE_CELL: usize = 256;

/// How a row or detail value is emphasised.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Tone {
    /// Normal text.
    #[default]
    Default,
    /// Dimmed text.
    Muted,
    /// Informational accent.
    Info,
    /// Something went well.
    Success,
    /// Needs attention.
    Warning,
    /// Failed.
    Error,
}

/// A small icon from the host's own set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Icon {
    /// A file.
    File,
    /// A text file.
    Text,
    /// A folder.
    Folder,
    /// A package.
    Package,
    /// A check mark.
    Check,
    /// A cross.
    Cross,
    /// An information sign.
    Info,
    /// A warning sign.
    Warning,
    /// A clock.
    Clock,
    /// A gear.
    Settings,
    /// A magnifier.
    Search,
    /// A refresh arrows symbol.
    Refresh,
    /// A plus sign.
    Plus,
    /// A play symbol.
    Play,
    /// A trash can.
    Trash,
    /// A pencil.
    Edit,
}

/// A button in the panel header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Action {
    /// Sent back in [`PanelEvent::Action`].
    pub id: String,
    /// Tooltip, and the button text without an icon.
    pub label: String,
    /// Icon shown instead of the label.
    #[serde(default)]
    pub icon: Option<Icon>,
}

/// A label and a value in the detail section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct KeyValue {
    /// Dimmed name.
    pub key: String,
    /// The value.
    pub value: String,
    /// Emphasis of the value.
    #[serde(default)]
    pub tone: Tone,
}

/// The detail section under the list, for example the selected row.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Detail {
    /// Heading.
    #[serde(default)]
    pub title: Option<String>,
    /// Text of up to [`MAX_DETAIL_TEXT`] bytes; line breaks are kept.
    #[serde(default)]
    pub text: Option<String>,
    /// Show `text` in a monospace font, so aligned columns and query output stay readable.
    #[serde(default)]
    pub mono: bool,
    /// Up to [`MAX_DETAIL_ROWS`] key-value rows.
    #[serde(default)]
    pub rows: Vec<KeyValue>,
    /// A table below the text and the key-value rows, for example a query result.
    #[serde(default)]
    pub table: Option<Table>,
}

/// A bounded table in the detail section.
///
/// At most [`MAX_TABLE_COLUMNS`] columns and [`MAX_TABLE_ROWS`] rows. Cells are single lines of at most [`MAX_TABLE_CELL`] bytes (an empty
/// cell is allowed); a row may have fewer cells than there are columns.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Table {
    /// Column titles, at least one.
    pub columns: Vec<String>,
    /// Rows of cell texts.
    #[serde(default)]
    pub rows: Vec<Vec<String>>,
}

/// A form below the detail section. Fields are the fields of [dialogs](crate::dialog).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Form {
    /// Heading.
    #[serde(default)]
    pub title: Option<String>,
    /// Text of the submit button.
    pub submit: String,
    /// Up to [`dialog::MAX_FIELDS`] fields. The host rebuilds the form, and keeps the entered
    /// values, only when the fields change.
    pub fields: Vec<dialog::Field>,
}

/// Everything about a panel except its rows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct PanelModel {
    /// Header buttons.
    #[serde(default)]
    pub actions: Vec<Action>,
    /// Placeholder of the search field; without it the list is not searchable.
    #[serde(default)]
    pub search: Option<String>,
    /// Rows of the list for an empty search, at most [`MAX_ROWS`].
    #[serde(default)]
    pub total: usize,
    /// Text shown when the list has no rows.
    #[serde(default)]
    pub empty: Option<String>,
    /// Id of the row to highlight.
    #[serde(default)]
    pub selected: Option<String>,
    /// The detail section.
    #[serde(default)]
    pub detail: Option<Detail>,
    /// The form.
    #[serde(default)]
    pub form: Option<Form>,
}

/// One row of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Row {
    /// Stable id, unique in the page; sent back in [`PanelEvent::Select`].
    pub id: String,
    /// Main text.
    pub title: String,
    /// Secondary text, shown dimmed.
    #[serde(default)]
    pub subtitle: Option<String>,
    /// Icon before the title.
    #[serde(default)]
    pub icon: Option<Icon>,
    /// Emphasis of the title.
    #[serde(default)]
    pub tone: Tone,
}

/// Parameters of [`super::method::PANEL_ROWS`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct RowsParams {
    /// Manifest id of the view.
    pub view: String,
    /// Index of the first row.
    pub offset: usize,
    /// Rows wanted, at most [`MAX_PAGE`].
    pub limit: usize,
    /// What the user typed in the search field; empty without a search.
    #[serde(default)]
    pub query: String,
}

/// Answer to [`super::method::PANEL_ROWS`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Rows {
    /// The requested rows; fewer than `limit` only at the end of the list.
    pub rows: Vec<Row>,
    /// Rows that match the query in all.
    pub total: usize,
}

/// Parameters of [`super::method::PANEL_EVENT`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct EventParams {
    /// Manifest id of the view.
    pub view: String,
    /// What the user did.
    pub event: PanelEvent,
}

/// What the user did in a panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum PanelEvent {
    /// A row was picked (click, or Enter after arrow keys).
    #[non_exhaustive]
    Select {
        /// Id of the row.
        row: String,
    },
    /// A header button was pressed.
    #[non_exhaustive]
    Action {
        /// Id of the action.
        action: String,
    },
    /// The form was submitted; values are checked against the fields first.
    #[non_exhaustive]
    Submit {
        /// One value per field id.
        values: BTreeMap<String, Value>,
    },
}

fn line(text: &str, max: usize) -> bool {
    super::valid_text(text, max)
}

fn optional_line(text: Option<&String>, max: usize) -> bool {
    text.is_none_or(|text| line(text, max))
}

impl PanelModel {
    /// Checks every limit of the model.
    ///
    /// # Errors
    /// Names the first broken rule.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.actions.len() > MAX_ACTIONS {
            return Err("too many panel actions");
        }
        let mut ids = HashSet::new();
        for action in &self.actions {
            if !line(&action.id, dialog::MAX_ID)
                || !line(&action.label, super::MAX_TEXT)
                || !ids.insert(action.id.as_str())
            {
                return Err("invalid panel action");
            }
        }
        if !optional_line(self.search.as_ref(), super::MAX_TEXT)
            || !optional_line(self.empty.as_ref(), super::MAX_TEXT)
        {
            return Err("invalid panel text");
        }
        if self.total > MAX_ROWS {
            return Err("too many panel rows");
        }
        if !self
            .selected
            .as_ref()
            .is_none_or(|id| line(id, super::MAX_TEXT))
        {
            return Err("invalid selected row");
        }
        if let Some(detail) = &self.detail {
            detail.validate()?;
        }
        if let Some(form) = &self.form {
            form.validate()?;
        }
        Ok(())
    }
}

impl Detail {
    fn validate(&self) -> Result<(), &'static str> {
        if !optional_line(self.title.as_ref(), super::MAX_TEXT) {
            return Err("invalid detail title");
        }
        if self.text.as_ref().is_some_and(|text| {
            text.len() > MAX_DETAIL_TEXT
                || text
                    .chars()
                    .any(|c| c.is_control() && c != '\n' && c != '\t')
        }) {
            return Err("invalid detail text");
        }
        if self.rows.len() > MAX_DETAIL_ROWS {
            return Err("too many detail rows");
        }
        if self
            .rows
            .iter()
            .any(|row| !line(&row.key, super::MAX_TEXT) || !line(&row.value, MAX_VALUE))
        {
            return Err("invalid detail row");
        }
        self.table.as_ref().map_or(Ok(()), Table::validate)
    }
}

impl Table {
    fn validate(&self) -> Result<(), &'static str> {
        if self.columns.is_empty() || self.columns.len() > MAX_TABLE_COLUMNS {
            return Err("invalid table columns");
        }
        if self.rows.len() > MAX_TABLE_ROWS {
            return Err("too many table rows");
        }
        let cell =
            |text: &String| text.len() <= MAX_TABLE_CELL && !text.chars().any(char::is_control);
        if !self.columns.iter().all(cell)
            || self
                .rows
                .iter()
                .any(|row| row.len() > self.columns.len() || !row.iter().all(cell))
        {
            return Err("invalid table cell");
        }
        Ok(())
    }
}

impl Form {
    fn validate(&self) -> Result<(), &'static str> {
        if !optional_line(self.title.as_ref(), dialog::MAX_LABEL)
            || !line(&self.submit, dialog::MAX_LABEL)
        {
            return Err("invalid form text");
        }
        let input = dialog::Input {
            token: String::new(),
            title: "Form".to_owned(),
            fields: self.fields.clone(),
        };
        input.validate().map_err(|_| "invalid form fields")
    }
}

impl Rows {
    /// Checks a page against the request that asked for it.
    ///
    /// # Errors
    /// Names the first broken rule.
    pub fn validate(&self, limit: usize) -> Result<(), &'static str> {
        if self.rows.len() > limit.min(MAX_PAGE) || self.total > MAX_ROWS {
            return Err("too many panel rows");
        }
        let mut ids = HashSet::new();
        for row in &self.rows {
            if !line(&row.id, super::MAX_TEXT)
                || !line(&row.title, super::MAX_TEXT)
                || !optional_line(row.subtitle.as_ref(), super::MAX_TEXT)
                || !ids.insert(row.id.as_str())
            {
                return Err("invalid panel row");
            }
        }
        Ok(())
    }
}

impl RowsParams {
    /// Whether the request stays within the limits an extension may rely on.
    pub fn is_valid(&self) -> bool {
        self.limit > 0
            && self.limit <= MAX_PAGE
            && self.query.len() <= MAX_QUERY
            && !self.query.chars().any(char::is_control)
    }
}

#[cfg(test)]
mod tests;
