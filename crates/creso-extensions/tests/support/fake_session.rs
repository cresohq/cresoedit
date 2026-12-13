//! Deliberately faulty session extension used only by the host lifecycle tests.
//!
//! The handshake purpose picks a broken handshake; anything else serves these methods:
//! - `echo` answers with its params, handle and revision; `released` lists released handles;
//! - `wait` runs until cancelled; `stubborn` ignores cancellation and answers after `params` ms;
//! - `stuck` stops reading host messages for a minute; `crash` aborts the process;
//! - `garbage`, `unknown-id` and `huge-error` write protocol violations.

use std::io::{self, BufRead, BufReader, Cursor, Read, Write};
use std::time::{Duration, Instant};

use creso_extension_api::session::{
    self, Context, ExtensionMessage, Handle, HostMessage, Incoming, MAX_MESSAGE, Reply, Service,
    VERSION,
};
use serde_json::{Value, json};

#[derive(Default)]
struct Fake {
    released: Vec<Handle>,
}

fn raw(message: &ExtensionMessage) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    let mut stdout = io::stdout();
    stdout.write_all(&line)?;
    stdout.flush()
}

fn hang() {
    std::thread::sleep(Duration::from_secs(60));
}

impl Service for Fake {
    fn call(&mut self, context: &mut Context<'_>, request: Incoming) -> Reply {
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
            "crash" => std::process::abort(),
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
            session::serve_io(input, io::stdout(), &["echo", "files"], Fake::default())?;
        }
    }
    Ok(())
}
