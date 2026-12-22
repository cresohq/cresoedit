//! The `query` panel: a form that runs a query, shows the result as a table and a monospace
//! summary, and drives the open `.browse` tab of this extension through the host.

use creso_extension_api::dialog::{Field, FieldKind};
use creso_extension_api::editors::Input;
use creso_extension_api::ui::panel::{
    Action, Detail, Form, Icon, MAX_TABLE_ROWS, PanelEvent, PanelModel, Table,
};
use creso_extension_api::ui::{Activation, HostAction};
use serde_json::Value;

use crate::tables;

/// The file that the panel creates and opens in the project folder.
pub(crate) const SAMPLE: &str = "sample.browse";

#[derive(Debug)]
struct Outcome {
    table: String,
    filter: String,
    rows: Vec<Vec<String>>,
}

#[derive(Debug, Default)]
pub(crate) struct Query {
    /// Project folder, from the `project` event.
    root: Option<String>,
    outcome: Option<Outcome>,
}

impl Query {
    /// A panel for the project folder `root`; the last result is dropped.
    pub(crate) const fn in_project(root: Option<String>) -> Self {
        Self {
            root,
            outcome: None,
        }
    }

    fn sample(&self) -> Option<String> {
        let root = self
            .root
            .as_deref()
            .filter(|root| !root.starts_with("ssh://"))?;
        Some(format!("{}/{SAMPLE}", root.trim_end_matches('/')))
    }

    pub(crate) fn model(&self) -> PanelModel {
        let detail = self.outcome.as_ref().map(|outcome| {
            let columns = tables::columns(&outcome.table).unwrap_or_default();
            let text = format!(
                "{table} where \"{filter}\"\n{count} rows{more}",
                table = outcome.table,
                filter = outcome.filter,
                count = outcome.rows.len(),
                more = if outcome.rows.len() == MAX_TABLE_ROWS {
                    " (first page)"
                } else {
                    ""
                },
            );
            let table = Table::new(
                columns
                    .iter()
                    .map(|(title, _)| (*title).to_owned())
                    .collect(),
            )
            .with_rows(outcome.rows.clone());
            Detail::new()
                .with_title("Result")
                .with_text(text)
                .with_mono(true)
                .with_table(table)
        });
        let form = Form::new(
            "Run",
            vec![
                Field::new(
                    "table",
                    "Table",
                    FieldKind::Choice {
                        options: tables::NAMES
                            .iter()
                            .map(|name| (*name).to_owned())
                            .collect(),
                    },
                )
                .with_default(tables::NAMES[0]),
                Field::new(
                    "filter",
                    "Contains",
                    FieldKind::Text {
                        placeholder: Some("for example 99".into()),
                    },
                ),
            ],
        )
        .with_title("Query");
        let mut model = PanelModel::new()
            .with_actions(vec![
                Action::new("open", "Open the sample table").with_icon(Icon::File),
            ])
            .with_empty("Run a query below, then open the sample table to follow it.")
            .with_form(form);
        model.detail = detail;
        model
    }

    pub(crate) fn event(&mut self, event: PanelEvent) -> Activation {
        match event {
            PanelEvent::Action { .. } => self.open_sample(),
            PanelEvent::Submit { values, .. } => {
                let text = |key: &str| {
                    values
                        .get(key)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .trim()
                        .to_owned()
                };
                let (table, filter) = (text("table"), text("filter"));
                let Some(rows) = tables::query(&table, &filter, MAX_TABLE_ROWS) else {
                    return message("Unknown table");
                };
                // Show the same table in the open tab, if there is one.
                let action = self.sample().map(|path| HostAction::EditorInput {
                    path,
                    input: Input::command(format!("table:{table}")),
                });
                self.outcome = Some(Outcome {
                    table,
                    filter,
                    rows,
                });
                let mut activation = Activation::new().with_refresh(true);
                activation.action = action;
                activation
            }
            _ => Activation::default(),
        }
    }

    fn open_sample(&self) -> Activation {
        let Some(path) = self.sample() else {
            return message("Open a local project first");
        };
        if !std::path::Path::new(&path).exists()
            && let Err(error) = std::fs::write(&path, "tables: records, states\n")
        {
            return message(&format!("Cannot create {SAMPLE}: {error}"));
        }
        Activation::new().with_action(HostAction::OpenFile { path })
    }
}

fn message(text: &str) -> Activation {
    Activation::new().with_message(text)
}
