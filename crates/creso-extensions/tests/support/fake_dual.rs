//! One executable for the tests of `extension::run_or_serve`: the command `shout` (one envelope
//! on stdin), the custom editor `grid` and the status view `mode` (a `hello` session).

use creso_extension_api::editors::{
    self, CellText, Column, Layout, Row, Rows, RowsParams, method as editor,
};
use creso_extension_api::extension::{self, Effect, Event};
use creso_extension_api::session::{Context, Handle, Incoming, Reply, Service};
use creso_extension_api::settings::Settings;
use creso_extension_api::ui::{self, ViewModel, method as view};

struct Dual;

fn reply(value: &impl serde::Serialize) -> Reply {
    serde_json::to_value(value).map_or_else(|error| Reply::Error(error.to_string()), Reply::Value)
}

impl Service for Dual {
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
                label: "session".into(),
                tooltip: None,
            }),
            other => Reply::Error(format!("unknown method {other}")),
        }
    }

    fn release(&mut self, _handle: Handle) {}
}

fn command(event: Event, _settings: Settings) -> Effect {
    match event {
        Event::Command { id, .. } if id == "shout" => Effect::Message {
            text: "command".into(),
        },
        _ => Effect::None,
    }
}

fn main() -> std::io::Result<()> {
    extension::run_or_serve(command, &[editors::CAPABILITY, ui::CAPABILITY], Dual)
}
