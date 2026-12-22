//! LSP Bridge: problems, hover text, completions, definitions and references from a language
//! server, `clangd` by default.
//!
//! A language server answers when it is ready, not when it is asked. Two things keep the bridge
//! from waiting for it:
//!
//! - Problems arrive seconds after an edit. The bridge answers `language.changed` at once with an
//!   empty report and sends the problems with [`Notifier::publish`] when the server has them.
//! - Questions are deferred ([`Context::defer`]). The server's answer goes to the
//!   [`Responder`] on the thread that reads the server's output, while the session goes on.
//!
//! Files are sent whole after every change, which every server supports. One server runs per
//! window; files of remote projects are left alone.

mod client;
mod position;

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use creso_extension_api::language::{
    self, ChangedParams, CompleteParams, CompletionItem, Completions, Diagnostic, Hover,
    HoverParams, Location, Locations, MAX_DIAGNOSTICS, MAX_HOVER, OpenedParams, PositionParams,
    Report, Severity, method,
};
use creso_extension_api::session::{
    self, Context, Handle, Incoming, Notifier, Reply, Responder, Service,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use self::client::Client;

/// Texts kept per file, so problems for a revision before the last edit still find their place.
const MAX_TEXTS: usize = 8;

/// A file the editor has open.
struct Document {
    handle: Handle,
    /// The last texts by revision, newest last.
    texts: VecDeque<(u64, Arc<str>)>,
}

impl Document {
    fn text(&self) -> Arc<str> {
        self.texts
            .back()
            .map_or_else(|| Arc::from(""), |(_, text)| Arc::clone(text))
    }

    fn push(&mut self, revision: u64, text: &str) {
        if self.texts.len() == MAX_TEXTS {
            self.texts.pop_front();
        }
        self.texts.push_back((revision, Arc::from(text)));
    }
}

/// Open files by URI, shared with the thread that reads the server's output.
#[derive(Clone, Default)]
struct Documents(Arc<Mutex<HashMap<String, Document>>>);

impl Documents {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Document>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The text of a file as the server knows it: as sent, or as it is on disk.
    fn read(&self, uri: &str) -> Option<(String, Arc<str>)> {
        let path = position::path(uri)?;
        let open = self.lock().get(uri).map(Document::text);
        let text = open.or_else(|| std::fs::read_to_string(&path).ok().map(Arc::from))?;
        Some((path, text))
    }
}

#[derive(Default)]
struct Bridge {
    notifier: Option<Notifier>,
    server: Option<Client>,
    documents: Documents,
    uris: HashMap<Handle, String>,
}

impl Bridge {
    /// The language server, started when needed.
    fn server(&mut self, command: &str, project: Option<&str>) -> Result<Client, String> {
        if let Some(server) = self.server.as_ref().filter(|server| server.is_running()) {
            return Ok(server.clone());
        }
        let (documents, notifier) = (self.documents.clone(), self.notifier.clone());
        let server = Client::start(command, project, move |method, params| {
            if method == "textDocument/publishDiagnostics"
                && let Some(notifier) = &notifier
            {
                publish(notifier, &documents, &params);
            }
        })
        .map_err(|error| format!("Cannot start “{command}”: {error}"))?;
        self.server = Some(server.clone());
        Ok(server)
    }

    fn open(
        &mut self,
        handle: Handle,
        revision: u64,
        opened: &OpenedParams,
        command: &str,
    ) -> Result<(), String> {
        if !opened.path.starts_with('/') {
            return Err("The language server only reads local files".into());
        }
        let server = self.server(command, opened.project.as_deref())?;
        let uri = position::uri(&opened.path);
        let text = opened.text.as_deref().unwrap_or_default();
        let mut document = Document {
            handle,
            texts: VecDeque::new(),
        };
        document.push(revision, text);
        self.documents.lock().insert(uri.clone(), document);
        let item =
            json!({"uri": uri, "languageId": opened.language, "version": revision, "text": text});
        server.notify("textDocument/didOpen", &json!({"textDocument": item}));
        self.uris.insert(handle, uri);
        Ok(())
    }

    fn change(&self, uri: &str, revision: u64, changed: ChangedParams) -> Result<(), String> {
        let text = {
            let mut documents = self.documents.lock();
            let document = documents.get_mut(uri).ok_or("The file is not open")?;
            let text = apply(&document.text(), changed)?;
            document.push(revision, &text);
            text
        };
        if let Some(server) = &self.server {
            let params = json!({
                "textDocument": {"uri": uri, "version": revision},
                "contentChanges": [{"text": text}]
            });
            server.notify("textDocument/didChange", &params);
        }
        Ok(())
    }

    fn close(&mut self, handle: Handle) {
        let Some(uri) = self.uris.remove(&handle) else {
            return;
        };
        self.documents.lock().remove(&uri);
        if let Some(server) = &self.server {
            let params = json!({"textDocument": {"uri": uri}});
            server.notify("textDocument/didClose", &params);
        }
    }

    /// Asks the server about a position and answers through `responder`.
    fn ask(
        &self,
        uri: &str,
        request: &Incoming,
        responder: Responder,
    ) -> Result<(), (Responder, String)> {
        let Some(server) = &self.server else {
            return Err((responder, "The language server is not running".into()));
        };
        let text = self
            .documents
            .lock()
            .get(uri)
            .map_or_else(|| Arc::from(""), Document::text);
        let asked = match request.method.as_str() {
            method::HOVER => params::<HoverParams>(request).map(|hover| hover.offset),
            method::COMPLETE => params::<CompleteParams>(request).map(|complete| complete.offset),
            _ => params::<PositionParams>(request).map(|position| position.offset),
        };
        let offset = match asked {
            Ok(offset) => offset,
            Err(message) => return Err((responder, message)),
        };
        let mut position = json!({
            "textDocument": {"uri": uri},
            "position": position::at(&text, offset)
        });
        let documents = self.documents.clone();
        match request.method.as_str() {
            method::HOVER => server.request("textDocument/hover", &position, move |answer| {
                responder.reply(to_reply(&answer.and_then(|answer| hover(&answer))));
            }),
            method::COMPLETE => {
                server.request("textDocument/completion", &position, move |answer| {
                    let items = answer.map(|answer| completions(&text, &answer));
                    responder.reply(to_reply(&items));
                });
            }
            asked => {
                let method = if asked == method::DEFINITION {
                    "textDocument/definition"
                } else {
                    if let Some(fields) = position.as_object_mut() {
                        fields.insert("context".into(), json!({"includeDeclaration": true}));
                    }
                    "textDocument/references"
                };
                server.request(method, &position, move |answer| {
                    let found = answer.map(|answer| locations(&documents, &answer));
                    responder.reply(to_reply(&found));
                });
            }
        }
        Ok(())
    }

    fn answer(&mut self, context: &mut Context<'_>, request: &Incoming) -> Result<Reply, String> {
        let handle = request.handle.ok_or("Expected a document")?;
        let revision = request.revision.unwrap_or_default();
        if request.method == method::OPENED {
            let command = context.settings().string("server").unwrap_or("clangd");
            self.open(handle, revision, &params(request)?, command)?;
            return Ok(to_reply(&Report::default()));
        }
        let uri = self
            .uris
            .get(&handle)
            .cloned()
            .ok_or("The file is not open")?;
        match request.method.as_str() {
            method::CHANGED => {
                self.change(&uri, revision, params(request)?)?;
                Ok(to_reply(&Report::default()))
            }
            method::SAVED => {
                if let Some(server) = &self.server {
                    let params = json!({"textDocument": {"uri": uri}});
                    server.notify("textDocument/didSave", &params);
                }
                Ok(to_reply(&Report::default()))
            }
            method::CLOSED => {
                self.close(handle);
                Ok(Reply::Value(Value::Null))
            }
            method::HOVER | method::COMPLETE | method::DEFINITION | method::REFERENCES => {
                // A request that was cancelled in the meantime needs no answer.
                let Some(responder) = context.defer() else {
                    return Ok(Reply::Cancelled);
                };
                if let Err((responder, message)) = self.ask(&uri, request, responder) {
                    responder.reply(Reply::Error(message));
                }
                Ok(Reply::Deferred)
            }
            other => Err(format!("Unknown method {other}")),
        }
    }
}

impl Service for Bridge {
    fn start(&mut self, _purpose: &str, _capabilities: &[String], notifier: Notifier) {
        self.notifier = Some(notifier);
    }

    fn call(&mut self, context: &mut Context<'_>, request: Incoming) -> Reply {
        self.answer(context, &request).unwrap_or_else(Reply::Error)
    }

    fn release(&mut self, handle: Handle) {
        self.close(handle);
    }
}

/// `text` after the edits of one change message.
fn apply(text: &str, changed: ChangedParams) -> Result<String, String> {
    let mut text = changed.text.unwrap_or_else(|| text.to_owned());
    for change in changed.changes {
        if text.get(change.range.clone()).is_none() {
            return Err("A change does not fit the text".into());
        }
        text.replace_range(change.range, &change.text.unwrap_or_default());
    }
    Ok(text)
}

/// Sends the problems the server found in one file to the editor.
fn publish(notifier: &Notifier, documents: &Documents, params: &Value) {
    let found = {
        let documents = documents.lock();
        let uri = params.get("uri").and_then(Value::as_str);
        uri.and_then(|uri| documents.get(uri)).and_then(|document| {
            // Without a version the problems are about the newest text.
            let version = params.get("version").and_then(Value::as_u64);
            let mut texts = document.texts.iter().rev();
            let (revision, text) =
                texts.find(|(revision, _)| version.is_none_or(|version| version == *revision))?;
            Some((document.handle, *revision, Arc::clone(text)))
        })
    };
    if let Some((handle, revision, text)) = found {
        notifier.publish(handle, revision, &Report::new(problems(&text, params)));
    }
}

fn problems(text: &str, params: &Value) -> Vec<Diagnostic> {
    let items = params.get("diagnostics").and_then(Value::as_array);
    items
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let message = item.get("message")?.as_str()?.trim();
            Some(Diagnostic {
                range: position::range(text, item.get("range")?)?,
                severity: match item.get("severity").and_then(Value::as_u64) {
                    Some(2) => Severity::Warning,
                    Some(3) => Severity::Info,
                    Some(4) => Severity::Hint,
                    _ => Severity::Error,
                },
                message: cut(message, language::MAX_MESSAGE).to_owned(),
                code: item
                    .get("code")
                    .and_then(Value::as_str)
                    .filter(|code| !code.is_empty() && code.len() <= language::MAX_CODE)
                    .map(str::to_owned),
                fixes: Vec::new(),
            })
        })
        .take(MAX_DIAGNOSTICS)
        .collect()
}

fn hover(answer: &Value) -> Option<Hover> {
    let contents = answer.get("contents")?;
    let text = contents.get("value").unwrap_or(contents).as_str()?.trim();
    (!text.is_empty()).then(|| Hover {
        text: cut(text, MAX_HOVER).to_owned(),
        markdown: contents.get("kind").and_then(Value::as_str) != Some("plaintext"),
    })
}

fn completions(text: &str, answer: &Value) -> Completions {
    let items = answer.get("items").unwrap_or(answer).as_array();
    let text_of = |item: &Value, name: &str| {
        let value = item.get(name).and_then(Value::as_str)?;
        Some(cut(value, language::assist::MAX_COMPLETION_LABEL).to_owned())
    };
    let items = items
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let edit = item.get("textEdit");
            let insert = edit
                .and_then(|edit| edit.get("newText"))
                .or_else(|| item.get("insertText"));
            let replace = edit.and_then(|edit| edit.get("range"));
            Some(CompletionItem {
                detail: text_of(item, "detail").filter(|detail| !detail.trim().is_empty()),
                insert: insert.and_then(Value::as_str).map(str::to_owned),
                replace: replace.and_then(|range| position::range(text, range)),
                ..CompletionItem::new(text_of(item, "label")?.trim())
            })
        })
        .take(language::assist::MAX_COMPLETIONS)
        .collect();
    Completions { items }
}

/// Definitions and references: one location, a list of them, or a list of links.
fn locations(documents: &Documents, answer: &Value) -> Locations {
    let one = std::slice::from_ref(answer);
    let items = answer.as_array().map_or(one, Vec::as_slice);
    let found = items.iter().filter_map(|item| {
        let uri = item
            .get("uri")
            .or_else(|| item.get("targetUri"))?
            .as_str()?;
        let range = item
            .get("range")
            .or_else(|| item.get("targetSelectionRange"))?;
        let (path, text) = documents.read(uri)?;
        Some(Location {
            path,
            range: position::range(&text, range)?,
        })
    });
    Locations::new(found.take(language::navigation::MAX_LOCATIONS).collect())
}

/// The longest start of `text` with at most `limit` bytes.
fn cut(text: &str, limit: usize) -> &str {
    let mut end = text.len().min(limit);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or_default()
}

fn params<T: DeserializeOwned>(request: &Incoming) -> Result<T, String> {
    serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())
}

fn to_reply(value: &impl serde::Serialize) -> Reply {
    Reply::encode(value)
}

fn main() -> std::io::Result<()> {
    session::serve(
        &[
            language::CAPABILITY,
            language::PUBLISH_CAPABILITY,
            language::HOVER_CAPABILITY,
            language::COMPLETION_CAPABILITY,
            language::DEFINITION_CAPABILITY,
            language::REFERENCES_CAPABILITY,
        ],
        Bridge::default(),
    )
}

#[cfg(all(test, unix))]
mod tests;
