//! Deliberately faulty session extension used only by the host lifecycle tests.
//!
//! The handshake purpose picks a broken handshake; anything else serves these methods:
//! - `echo` answers with its params, handle and revision; `released` lists released handles;
//!   `settings` answers with the current setting values;
//! - `wait` runs until cancelled; `stubborn` ignores cancellation and answers after `params` ms;
//! - `stuck` stops reading host messages for a minute; `crash` ends the process by
//!   unwinding out of `main` (exit status 101; unlike `abort()`, no core dump is written), with
//!   a path in `params` only once that file exists;
//! - `garbage`, `unknown-id` and `huge-error` write protocol violations;
//! - `ui.events`, `ui.render` and `ui.activate` implement views `count` (a status item listing
//!   how many events arrived), `saved` (a tree of saved paths) and `wrong` (a status view that
//!   answers with a tree). Activating item `refresh` requests a render of `count`.
//! - `ui.render` of view `broken` answers with a tree that uses one ID twice; `ui.panel-rows`
//!   with the query `too-many` sends one row more than asked for, and `ui.panel-event` for the
//!   row `long` answers with a message above the limit.
//! - `progress` reports progress twice (the second within the rate limit) and runs until
//!   cancelled; `ask` shows a pick list and `answers` lists the answers received so far;
//!   `bad-dialog` writes a dialog without items.
//! - `refresh-flood` and `dialog-flood` send refresh requests or dialogs without pause for
//!   `params` ms; `big-reply` answers with 3 MiB, `huge-reply` writes a result above the
//!   protocol maximum.

use std::io::{self, BufRead, BufReader, Cursor, Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use creso_extension_api::dialog::{Dialog, Pick, PickItem};
use creso_extension_api::session::{
    self, Context, ExtensionMessage, Handle, HostMessage, Incoming, MAX_MESSAGE, Notifier, Reply,
    Service, VERSION,
};
use creso_extension_api::ui::panel::{PanelModel, Row, Rows, RowsParams};
use creso_extension_api::ui::{Activation, Event, EventBatch, TreeItem, ViewModel};
use serde_json::{Value, json};

#[derive(Default)]
struct Fake {
    released: Vec<Handle>,
    events: Vec<Event>,
    notifier: Option<Notifier>,
    answers: Vec<creso_extension_api::dialog::Answer>,
}

impl Fake {
    fn views(&mut self, request: &Incoming) -> Option<Reply> {
        let value = match request.method.as_str() {
            "ui.events" => {
                let batch: EventBatch = serde_json::from_value(request.params.clone()).ok()?;
                self.events.extend(batch.events);
                Value::Null
            }
            "ui.render" => {
                let model = match request.params.get("view").and_then(Value::as_str)? {
                    "panel" => ViewModel::Panel(Box::new(PanelModel::new().with_total(250))),
                    "count" => ViewModel::Status {
                        label: format!("{} events", self.events.len()),
                        tooltip: self.events.iter().rev().find_map(|event| match event {
                            Event::Project { root, .. } => root.clone(),
                            _ => None,
                        }),
                    },
                    "broken" => ViewModel::Tree {
                        items: vec![TreeItem::new("same", "One"), TreeItem::new("same", "Two")],
                        empty: None,
                    },
                    view => ViewModel::Tree {
                        items: self
                            .events
                            .iter()
                            .filter_map(|event| match event {
                                Event::Saved { path, .. } => Some(TreeItem::new(path, path)),
                                _ => None,
                            })
                            .collect(),
                        empty: Some(format!("Nothing saved in {view}")),
                    },
                };
                serde_json::to_value(model).ok()?
            }
            "ui.panel-rows" => {
                let params: RowsParams = serde_json::from_value(request.params.clone()).ok()?;
                let extra = usize::from(params.query == "too-many");
                let rows = (params.offset..250)
                    .take(params.limit + extra)
                    .map(|index| Row::new(index.to_string(), format!("{}{index}", params.query)))
                    .collect();
                serde_json::to_value(Rows::new(rows, 250)).ok()?
            }
            "ui.panel-event" => {
                let event = request.params.get("event")?;
                let message = if event.get("row").and_then(Value::as_str) == Some("long") {
                    "x".repeat(64 * 1024)
                } else {
                    event.to_string()
                };
                serde_json::to_value(Activation::new().with_message(message).with_refresh(true))
                    .ok()?
            }
            "ui.activate" => {
                if request.params.get("item").and_then(Value::as_str) == Some("refresh") {
                    self.notifier
                        .as_ref()
                        .map(|notifier| notifier.refresh("count"));
                }
                serde_json::to_value(Activation::new().with_message("Activated")).ok()?
            }
            _ => return None,
        };
        Some(Reply::Value(value))
    }
}

fn raw(message: &ExtensionMessage) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    let mut stdout = io::stdout();
    stdout.write_all(&line)?;
    stdout.flush()
}

/// Calls `write` as fast as the pipe takes it for `millis` ms; stops when the host closes it.
fn flood(millis: u64, write: impl Fn() -> io::Result<()>) -> io::Result<()> {
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(millis) {
        write()?;
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

fn hang() {
    std::thread::sleep(Duration::from_secs(60));
}

impl Service for Fake {
    fn start(&mut self, _purpose: &str, _capabilities: &[String], notifier: Notifier) {
        self.notifier = Some(notifier);
    }

    fn call(&mut self, context: &mut Context<'_>, request: Incoming) -> Reply {
        if let Some(reply) = self.views(&request) {
            return reply;
        }
        let id = request.id;
        let written = match request.method.as_str() {
            "echo" => {
                return Reply::Value(json!({
                    "params": request.params,
                    "handle": request.handle,
                    "revision": request.revision,
                }));
            }
            "released" => return Reply::Value(json!(self.released)),
            "answers" => return Reply::Value(json!(self.answers)),
            "progress" => {
                let _ = context.progress("Indexing", Some(10), true);
                let _ = context.progress("Indexing", Some(20), true);
                let started = Instant::now();
                while !context.is_cancelled() && started.elapsed() < Duration::from_secs(30) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                return Reply::Cancelled;
            }
            "ask" => context.show(pick(vec![PickItem::new("a", "A")])),
            "ask-document" => context.show_for(
                creso_extension_api::session::Handle(3),
                pick(vec![PickItem::new("b", "B")]),
            ),
            "bad-dialog" => raw(&ExtensionMessage::Dialog {
                dialog: pick(Vec::new()),
                handle: None,
            }),
            "refresh-flood" => flood(request.params.as_u64().unwrap_or(0), || {
                raw(&ExtensionMessage::Refresh {
                    view: "count".into(),
                })
            }),
            "dialog-flood" => flood(request.params.as_u64().unwrap_or(0), || {
                raw(&ExtensionMessage::Dialog {
                    dialog: pick(vec![PickItem::new("a", "A")]),
                    handle: None,
                })
            }),
            "big-reply" => return Reply::Value(Value::from("x".repeat(3 * 1024 * 1024))),
            "huge-reply" => raw(&ExtensionMessage::Result {
                id,
                value: Value::from("x".repeat(5 * 1024 * 1024)),
            }),
            "settings" => return Reply::Value(json!(context.settings())),
            "wait" => {
                let started = Instant::now();
                while !context.is_cancelled() && started.elapsed() < Duration::from_secs(30) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                return Reply::Cancelled;
            }
            "stubborn" => {
                std::thread::sleep(Duration::from_millis(request.params.as_u64().unwrap_or(0)));
                return Reply::Value(Value::from("late"));
            }
            "stuck" => {
                hang();
                return Reply::Value(Value::Null);
            }
            "crash" => {
                if let Some(signal) = request.params.as_str() {
                    let started = Instant::now();
                    while !Path::new(signal).exists() && started.elapsed() < Duration::from_secs(60)
                    {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
                std::panic::resume_unwind(Box::new("crash requested"))
            }
            "garbage" => io::stdout().write_all(b"not json\n"),
            "unknown-id" => raw(&ExtensionMessage::Result {
                id: id + 1000,
                value: Value::Null,
            }),
            "huge-error" => raw(&ExtensionMessage::Error {
                id,
                message: "x".repeat(MAX_MESSAGE + 1),
            }),
            _ => return Reply::Error("unknown method".into()),
        };
        match written {
            Ok(()) => Reply::Value(Value::Null),
            Err(error) => Reply::Error(error.to_string()),
        }
    }

    fn release(&mut self, handle: Handle) {
        self.released.push(handle);
    }

    fn answer(&mut self, answer: creso_extension_api::dialog::Answer) {
        self.answers.push(answer);
    }
}

fn pick(items: Vec<PickItem>) -> Dialog {
    Dialog::Pick(Pick::new("choose", "Choose", items))
}

fn main() -> io::Result<()> {
    let mut stdin = BufReader::new(io::stdin());
    let mut first = Vec::new();
    stdin.read_until(b'\n', &mut first)?;
    let Ok(HostMessage::Hello {
        purpose,
        mut capabilities,
        ..
    }) = serde_json::from_slice(&first)
    else {
        return Err(io::Error::other("expected hello"));
    };
    match purpose.as_str() {
        "fault.bad-version" => {
            raw(&ExtensionMessage::Ready {
                api_version: VERSION + 1,
                capabilities,
            })?;
            hang();
        }
        "fault.extra-capability" => {
            capabilities.push("sneaky".into());
            raw(&ExtensionMessage::Ready {
                api_version: VERSION,
                capabilities,
            })?;
            hang();
        }
        "fault.request-first" => {
            raw(&ExtensionMessage::Result {
                id: 1,
                value: Value::Null,
            })?;
            hang();
        }
        "fault.silent" => hang(),
        "fault.exit" => return Err(io::Error::other("exit before the handshake")),
        _ => {
            let input = Cursor::new(first).chain(stdin);
            session::serve_io(
                input,
                io::stdout(),
                &["echo", "files", "ui.views"],
                Fake::default(),
            )?;
        }
    }
    Ok(())
}
