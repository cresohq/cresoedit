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
            Detail {
                title: Some("Result".into()),
                text: Some(text),
                mono: true,
                rows: Vec::new(),
                table: Some(Table {
                    columns: columns
                        .iter()
                        .map(|(title, _)| (*title).to_owned())
                        .collect(),
                    rows: outcome.rows.clone(),
                }),
            }
        });
        PanelModel {
            actions: vec![Action {
                id: "open".into(),
                label: "Open the sample table".into(),
                icon: Some(Icon::File),
            }],
            empty: Some("Run a query below, then open the sample table to follow it.".into()),
            detail,
            form: Some(Form {
                title: Some("Query".into()),
                submit: "Run".into(),
                fields: vec![
                    Field {
                        id: "table".into(),
                        label: "Table".into(),
                        kind: FieldKind::Choice {
                            options: tables::NAMES
                                .iter()
                                .map(|name| (*name).to_owned())
                                .collect(),
                        },
                        default: Some(Value::from(tables::NAMES[0])),
                        error: None,
                    },
                    Field {
                        id: "filter".into(),
                        label: "Contains".into(),
                        kind: FieldKind::Text {
                            placeholder: Some("for example 99".into()),
                        },
                        default: None,
                        error: None,
                    },
                ],
            }),
            ..PanelModel::default()
        }
    }

    pub(crate) fn event(&mut self, event: PanelEvent) -> Activation {
        match event {
            PanelEvent::Action { .. } => self.open_sample(),
            PanelEvent::Submit { values } => {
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
                    input: Input::Command {
                        id: format!("table:{table}"),
                    },
                });
                self.outcome = Some(Outcome {
                    table,
                    filter,
                    rows,
                });
                Activation {
                    refresh: true,
                    action,
                    ..Activation::default()
                }
            }
            PanelEvent::Select { .. } => Activation::default(),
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
        Activation {
            action: Some(HostAction::OpenFile { path }),
            ..Activation::default()
        }
    }
}

fn message(text: &str) -> Activation {
    Activation {
        message: Some(text.into()),
        ..Activation::default()
    }
}
