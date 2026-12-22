//! A package whose parts share one session: the custom editor `grid`, the status view `mode`,
//! which counts how often the command `shout` ran, and that command.

use creso_extension_api::editors::{
    self, CellText, Column, Layout, Row, Rows, RowsParams, method as editor,
};
use creso_extension_api::extension::{EVENT_CAPABILITY, Effect, Event};
use creso_extension_api::session::{self, Context, Incoming, Reply, Service};
use creso_extension_api::ui::{self, ViewModel, method as view};

#[derive(Default)]
struct Package {
    shouts: usize,
}

fn reply(value: &impl serde::Serialize) -> Reply {
    serde_json::to_value(value).map_or_else(|error| Reply::Error(error.to_string()), Reply::Value)
}

impl Service for Package {
    fn call(&mut self, _context: &mut Context<'_>, request: Incoming) -> Reply {
        match request.method.as_str() {
            editor::OPEN => reply(&Layout {
                rows: 3,
                columns: vec![Column {
                    title: "A".into(),
                    width: 10,
                    align: editors::Align::Start,
                    gap: 0,
                }],
                ..Layout::default()
            }),
            editor::ROWS => {
                let Ok(params) = serde_json::from_value::<RowsParams>(request.params) else {
                    return Reply::Error("bad rows".into());
                };
                let end = params.start.saturating_add(u64::from(params.count)).min(3);
                let rows = (params.start..end)
                    .map(|row| Row {
                        header: None,
                        cells: vec![CellText::plain(format!("row {row}"))],
                    })
                    .collect();
                reply(&Rows { rows })
            }
            view::EVENTS => Reply::Value(serde_json::Value::Null),
            view::RENDER => reply(&ViewModel::Status {
                label: format!("{} shouts", self.shouts),
                tooltip: None,
            }),
            other => Reply::Error(format!("unknown method {other}")),
        }
    }

    fn event(&mut self, _context: &mut Context<'_>, event: Event) -> Reply {
        match event {
            Event::Command { id, .. } if id == "shout" => {
                self.shouts += 1;
                Effect::Message { text: "HEY".into() }.into()
            }
            _ => Effect::None.into(),
        }
    }
}

fn main() -> std::io::Result<()> {
    session::serve(
        &[editors::CAPABILITY, ui::CAPABILITY, EVENT_CAPABILITY],
        Package::default(),
    )
}
