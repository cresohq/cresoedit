//! A small client for one language server process: framing, request ids and the start-up order.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};

/// Largest message taken from the server.
const MAX_MESSAGE: usize = 64 * 1024 * 1024;

type Callback = Box<dyn FnOnce(Option<Value>) + Send>;

#[derive(Default)]
struct State {
    next: u64,
    /// Who waits for which answer. Dropped callbacks mean the server ended.
    waiting: HashMap<u64, Callback>,
    /// Messages written before the server answered `initialize`.
    early: Option<Vec<Value>>,
    /// Messages for the thread that writes to the server. Writing under the lock could block
    /// for good: a server that waits for us to read its output reads no input.
    input: Option<Sender<String>>,
}

/// A running language server. Cheap to clone.
#[derive(Clone)]
pub(super) struct Client(Arc<Mutex<State>>);

impl Client {
    /// Starts `command` for the project at `root`. `notified` receives the server's
    /// notifications on a thread of its own.
    pub(super) fn start(
        command: &str,
        root: Option<&str>,
        notified: impl Fn(&str, Value) + Send + 'static,
    ) -> io::Result<Self> {
        let mut words = command.split_whitespace();
        let program = words
            .next()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no language server"))?;
        let mut child = Command::new(program)
            .args(words)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (input, messages) = mpsc::channel();
        if let Some(stdin) = child.stdin.take() {
            std::thread::spawn(move || write_all(stdin, &messages));
        }
        let client = Self(Arc::new(Mutex::new(State {
            early: Some(Vec::new()),
            input: Some(input),
            ..State::default()
        })));
        let output = child.stdout.take();
        let reader = client.clone();
        std::thread::spawn(move || {
            if let Some(output) = output {
                reader.read(BufReader::new(output), &notified);
            }
            reader.ended(&mut child);
        });
        client.initialize(root);
        Ok(client)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn initialize(&self, root: Option<&str>) {
        let uri = root.map(super::position::uri);
        let params = json!({
            "processId": std::process::id(),
            "rootUri": uri,
            "capabilities": {
                "textDocument": {
                    "publishDiagnostics": { "versionSupport": true },
                    "hover": { "contentFormat": ["markdown", "plaintext"] },
                    "completion": { "completionItem": { "snippetSupport": false } }
                }
            }
        });
        let client = self.clone();
        let id = self.expect(Box::new(move |_| {
            let early = client.state().early.take().unwrap_or_default();
            client.write(&json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));
            for message in early {
                client.write(&message);
            }
        }));
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": "initialize", "params": params}));
    }

    fn expect(&self, callback: Callback) -> u64 {
        let mut state = self.state();
        state.next += 1;
        let id = state.next;
        state.waiting.insert(id, callback);
        id
    }

    pub(super) fn is_running(&self) -> bool {
        self.state().input.is_some()
    }

    /// Asks the server. `answered` runs on the reader thread, with `None` for an error.
    pub(super) fn request(
        &self,
        method: &str,
        params: &Value,
        answered: impl FnOnce(Option<Value>) + Send + 'static,
    ) {
        let id = self.expect(Box::new(answered));
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
    }

    pub(super) fn notify(&self, method: &str, params: &Value) {
        self.send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    /// Writes a message once the server is ready.
    fn send(&self, message: Value) {
        if let Some(early) = &mut self.state().early {
            early.push(message);
            return;
        }
        self.write(&message);
    }

    fn write(&self, message: &Value) {
        let body = message.to_string();
        let mut state = self.state();
        let sent = state.input.as_ref().is_some_and(|input| {
            let framed = format!("Content-Length: {}\r\n\r\n{body}", body.len());
            input.send(framed).is_ok()
        });
        if !sent {
            state.input = None;
        }
    }

    fn read(&self, mut output: impl BufRead, notified: &impl Fn(&str, Value)) {
        while let Some(mut message) = frame(&mut output) {
            let method = message.get("method").and_then(Value::as_str);
            let id = message.get("id").cloned();
            match (method.map(str::to_owned), id) {
                // The server asks something, for example for its settings: we have no answer.
                (Some(_), Some(id)) => {
                    self.write(&json!({"jsonrpc": "2.0", "id": id, "result": null}));
                }
                (Some(method), None) => {
                    let params = message.get_mut("params").map(Value::take);
                    notified(&method, params.unwrap_or_default());
                }
                (None, id) => {
                    let waiting = id
                        .and_then(|id| id.as_u64())
                        .and_then(|id| self.state().waiting.remove(&id));
                    if let Some(answered) = waiting {
                        answered(message.get_mut("result").map(Value::take));
                    }
                }
            }
        }
    }

    fn ended(&self, child: &mut Child) {
        let waiting = {
            let mut state = self.state();
            state.input = None;
            std::mem::take(&mut state.waiting)
        };
        drop(waiting);
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Writes the messages until the server stops reading or nobody sends any more.
fn write_all(mut stdin: ChildStdin, messages: &Receiver<String>) {
    for message in messages {
        if stdin
            .write_all(message.as_bytes())
            .and_then(|()| stdin.flush())
            .is_err()
        {
            break;
        }
    }
}

/// Reads one message. `None` at the end of the output or when it is no LSP message.
fn frame(output: &mut impl BufRead) -> Option<Value> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if output.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let length = length.filter(|length| *length <= MAX_MESSAGE)?;
    let mut body = vec![0; length];
    output.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

#[cfg(test)]
mod tests {
    use super::frame;

    #[test]
    fn frames_end_where_their_header_says() {
        let mut input =
            &b"Content-Type: x\r\nContent-Length: 7\r\n\r\n{\"a\":1}Content-Length: 2\r\n\r\n{}"[..];
        assert_eq!(frame(&mut input), Some(serde_json::json!({"a": 1})));
        assert_eq!(frame(&mut input), Some(serde_json::json!({})));
        assert_eq!(frame(&mut input), None);
        assert_eq!(frame(&mut &b"hello\r\n\r\n"[..]), None);
    }
}
