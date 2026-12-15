//! Data Browser: two sidebar panels without any drawing code.
//!
//! `records` lists a million synthetic records. The host asks for the visible rows page by page,
//! so the extension never builds the whole list. It searches by id, shows the selected record in
//! the detail section and has a header action that reverses the order. `tasks` is a small list
//! with a form that adds a task; selecting a task marks it done.
//!
//! `query` runs a query from a form and shows the result as a table and a monospace summary. It
//! drives the editor too: **Open the sample table** opens `sample.browse` in the project through
//! the host, and running a query switches that tab (if it is open) to the queried table. The tab
//! is a separate session, so the panel cannot reach it itself: the host routes the action.

mod grid;
mod query;
mod tables;

use std::collections::HashMap;

use creso_extension_api::dialog::{Field, FieldKind};
use creso_extension_api::editors;
use creso_extension_api::session::{self, Context, Handle, Incoming, Reply, Service};
use creso_extension_api::ui::panel::{
    Action, Detail, EventParams, Form, Icon, KeyValue, PanelEvent, PanelModel, Row, Rows,
    RowsParams, Tone,
};
use creso_extension_api::ui::{
    self, Activation, Event, EventBatch, RenderParams, ViewModel, method,
};
use serde_json::Value;

/// Records in the synthetic data source. Nothing stores them: a record follows from its number.
const RECORDS: u64 = 1_000_000;
const STATES: [&str; 5] = ["queued", "running", "done", "failed", "paused"];

#[derive(Debug, Default)]
struct Task {
    title: String,
    priority: String,
    done: bool,
}

#[derive(Debug, Default)]
struct Browser {
    reversed: bool,
    selected: Option<u64>,
    /// The number of records that matched the last search, so a page request does not count again.
    counted: Option<(String, usize)>,
    tasks: Vec<Task>,
    selected_task: Option<usize>,
    query: query::Query,
    /// Open `.browse` tabs, by handle (the `editors` session).
    grids: HashMap<Handle, grid::Grid>,
}

fn state(number: u64) -> usize {
    usize::try_from(number % 5).unwrap_or(0)
}

/// The record numbers that contain `query`, in display order.
fn matching(query: &str, reversed: bool) -> Box<dyn Iterator<Item = u64> + '_> {
    let keep = move |number: &u64| query.is_empty() || number.to_string().contains(query);
    if reversed {
        Box::new((0..RECORDS).rev().filter(keep))
    } else {
        Box::new((0..RECORDS).filter(keep))
    }
}

fn record_row(number: u64) -> Row {
    let state = state(number);
    let (icon, tone) = match state {
        2 => (Icon::Check, Tone::Success),
        3 => (Icon::Cross, Tone::Error),
        1 => (Icon::Play, Tone::Info),
        4 => (Icon::Clock, Tone::Warning),
        _ => (Icon::File, Tone::Default),
    };
    Row {
        id: number.to_string(),
        title: format!("Record {number:07}"),
        subtitle: STATES.get(state).map(|text| (*text).to_owned()),
        icon: Some(icon),
        tone,
    }
}

fn pair(key: &str, value: String) -> KeyValue {
    KeyValue {
        key: key.into(),
        value,
        tone: Tone::Default,
    }
}

impl Browser {
    fn records_model(&self) -> PanelModel {
        let detail = self.selected.map(|number| Detail {
            title: Some(format!("Record {number:07}")),
            text: Some("A synthetic record. Its fields follow from its number.".into()),
            rows: vec![
                pair("Id", number.to_string()),
                pair(
                    "State",
                    STATES
                        .get(state(number))
                        .copied()
                        .unwrap_or_default()
                        .into(),
                ),
                pair(
                    "Checksum",
                    format!("{:06}", number.wrapping_mul(2_654_435_761) % 1_000_000),
                ),
            ],
            ..Detail::default()
        });
        PanelModel {
            actions: vec![Action {
                id: "reverse".into(),
                label: if self.reversed {
                    "Oldest first"
                } else {
                    "Newest first"
                }
                .into(),
                icon: Some(Icon::Refresh),
            }],
            search: Some("Search by id".into()),
            total: usize::try_from(RECORDS).unwrap_or(usize::MAX),
            empty: None,
            selected: self.selected.map(|number| number.to_string()),
            detail,
            form: None,
        }
    }

    fn tasks_model(&self) -> PanelModel {
        let detail = self
            .selected_task
            .and_then(|index| self.tasks.get(index))
            .map(|task| Detail {
                title: Some(task.title.clone()),
                text: None,
                rows: vec![
                    pair("Priority", task.priority.clone()),
                    pair("Done", if task.done { "yes" } else { "no" }.into()),
                ],
                ..Detail::default()
            });
        PanelModel {
            actions: vec![Action {
                id: "clear".into(),
                label: "Remove done tasks".into(),
                icon: Some(Icon::Trash),
            }],
            search: None,
            total: self.tasks.len(),
            empty: Some("No tasks yet. Add one below.".into()),
            selected: self.selected_task.map(|index| index.to_string()),
            detail,
            form: Some(Form {
                title: Some("New task".into()),
                submit: "Add".into(),
                fields: vec![
                    Field {
                        id: "title".into(),
                        label: "Title".into(),
                        kind: FieldKind::Text { placeholder: None },
                        default: None,
                        error: None,
                    },
                    Field {
                        id: "priority".into(),
                        label: "Priority".into(),
                        kind: FieldKind::Choice {
                            options: vec!["low".into(), "normal".into(), "high".into()],
                        },
                        default: Some(Value::from("normal")),
                        error: None,
                    },
                ],
            }),
        }
    }

    fn rows(&mut self, params: &RowsParams) -> Rows {
        if params.view == "tasks" {
            let rows = self
                .tasks
                .iter()
                .enumerate()
                .skip(params.offset)
                .take(params.limit)
                .map(|(index, task)| Row {
                    id: index.to_string(),
                    title: task.title.clone(),
                    subtitle: Some(task.priority.clone()),
                    icon: Some(if task.done { Icon::Check } else { Icon::Clock }),
                    tone: if task.done {
                        Tone::Success
                    } else {
                        Tone::Default
                    },
                })
                .collect();
            return Rows {
                rows,
                total: self.tasks.len(),
            };
        }
        if params.query.is_empty() {
            // Without a search a row follows from its position: nothing is scanned.
            let total = usize::try_from(RECORDS).unwrap_or(usize::MAX);
            let last = RECORDS.saturating_sub(1);
            let rows = (params.offset..total)
                .take(params.limit)
                .map(|position| {
                    let position = u64::try_from(position).unwrap_or(0);
                    record_row(if self.reversed {
                        last - position
                    } else {
                        position
                    })
                })
                .collect();
            return Rows { rows, total };
        }
        let total = match &self.counted {
            Some((query, total)) if *query == params.query => *total,
            _ => {
                let total = matching(&params.query, self.reversed).count();
                self.counted = Some((params.query.clone(), total));
                total
            }
        };
        let rows = matching(&params.query, self.reversed)
            .skip(params.offset)
            .take(params.limit)
            .map(record_row)
            .collect();
        Rows { rows, total }
    }

    fn event(&mut self, params: EventParams) -> Activation {
        let refresh = |message: Option<&str>| Activation {
            message: message.map(str::to_owned),
            refresh: true,
            ..Activation::default()
        };
        match (params.view.as_str(), params.event) {
            ("records", PanelEvent::Select { row }) => {
                self.selected = row.parse().ok();
                refresh(None)
            }
            ("records", PanelEvent::Action { .. }) => {
                self.reversed = !self.reversed;
                self.counted = None;
                refresh(Some("Order reversed"))
            }
            ("tasks", PanelEvent::Select { row }) => {
                let index = row.parse::<usize>().ok();
                if let Some(task) = index.and_then(|index| self.tasks.get_mut(index)) {
                    task.done = !task.done;
                }
                self.selected_task = index;
                refresh(None)
            }
            ("tasks", PanelEvent::Action { .. }) => {
                self.tasks.retain(|task| !task.done);
                self.selected_task = None;
                refresh(Some("Removed the done tasks"))
            }
            ("tasks", PanelEvent::Submit { values }) => {
                let text = |key: &str| {
                    values
                        .get(key)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .trim()
                        .to_owned()
                };
                let title = text("title");
                if title.is_empty() || title.len() > ui::MAX_TEXT {
                    return Activation {
                        message: Some("A task needs a title".into()),
                        ..Activation::default()
                    };
                }
                self.tasks.push(Task {
                    title,
                    priority: text("priority"),
                    done: false,
                });
                refresh(Some("Task added"))
            }
            ("query", event) => self.query.event(event),
            _ => Activation::default(),
        }
    }
}

fn parse<T: serde::de::DeserializeOwned>(params: Value) -> Result<T, Reply> {
    serde_json::from_value(params).map_err(|error| Reply::Error(error.to_string()))
}

fn to_reply(value: &impl serde::Serialize) -> Reply {
    serde_json::to_value(value).map_or_else(|error| Reply::Error(error.to_string()), Reply::Value)
}

impl Service for Browser {
    fn call(&mut self, _context: &mut Context<'_>, request: Incoming) -> Reply {
        if let Some(reply) = request
            .handle
            .and_then(|handle| grid::handle(&mut self.grids, handle, &request))
        {
            return reply;
        }
        match request.method.as_str() {
            method::EVENTS => {
                if let Ok(batch) = parse::<EventBatch>(request.params) {
                    for event in batch.events {
                        if let Event::Project { root, .. } = event {
                            self.query = query::Query::in_project(root);
                        }
                    }
                }
                Reply::Value(Value::Null)
            }
            method::RENDER => match parse::<RenderParams>(request.params) {
                Ok(params) if params.view == "records" => {
                    to_reply(&ViewModel::Panel(Box::new(self.records_model())))
                }
                Ok(params) if params.view == "tasks" => {
                    to_reply(&ViewModel::Panel(Box::new(self.tasks_model())))
                }
                Ok(params) if params.view == "query" => {
                    to_reply(&ViewModel::Panel(Box::new(self.query.model())))
                }
                Ok(_) => Reply::Error("Unknown view".into()),
                Err(reply) => reply,
            },
            method::PANEL_ROWS => match parse::<RowsParams>(request.params) {
                Ok(params) => to_reply(&self.rows(&params)),
                Err(reply) => reply,
            },
            method::PANEL_EVENT => match parse::<EventParams>(request.params) {
                Ok(params) => to_reply(&self.event(params)),
                Err(reply) => reply,
            },
            other => Reply::Error(format!("Unknown method {other}")),
        }
    }

    fn release(&mut self, handle: Handle) {
        self.grids.remove(&handle);
    }
}

fn main() -> std::io::Result<()> {
    session::serve(&[ui::CAPABILITY, editors::CAPABILITY], Browser::default())
}

#[cfg(test)]
mod tests;
