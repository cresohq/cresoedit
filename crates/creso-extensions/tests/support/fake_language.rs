//! A language tool for the tests: mirrors full-text documents and reports every `TODO` with a fix
//! that replaces it by `DONE`. Hovers answer with the offset. Opening a file named `crash.txt`
//! ends the process.

use std::collections::HashMap;

use creso_extension_api::editors::Replacement;
use creso_extension_api::language::{
    self, ChangedParams, Diagnostic, Fix, Hover, HoverParams, OpenedParams, Report, Severity,
    method,
};
use creso_extension_api::session::{self, Context, Handle, Incoming, Reply, Service};

#[derive(Default)]
struct Lint {
    documents: HashMap<Handle, String>,
}

fn reply(value: &impl serde::Serialize) -> Reply {
    serde_json::to_value(value).map_or_else(|error| Reply::Error(error.to_string()), Reply::Value)
}

fn report(text: &str) -> Report {
    let diagnostics = text
        .match_indices("TODO")
        .map(|(start, _)| Diagnostic {
            range: start..start + 4,
            severity: Severity::Warning,
            message: "Unfinished work".into(),
            code: Some("todo".into()),
            fixes: vec![Fix {
                title: "Mark as done".into(),
                edits: vec![Replacement {
                    range: start..start + 4,
                    text: "DONE".into(),
                }],
            }],
        })
        .collect();
    Report::new(diagnostics)
}

fn params<T: serde::de::DeserializeOwned>(request: &Incoming) -> Result<T, Reply> {
    serde_json::from_value(request.params.clone()).map_err(|error| Reply::Error(error.to_string()))
}

impl Lint {
    fn handle(&mut self, request: &Incoming) -> Result<Reply, Reply> {
        let handle = request
            .handle
            .ok_or_else(|| Reply::Error("no handle".into()))?;
        match request.method.as_str() {
            method::OPENED => {
                let opened: OpenedParams = params(request)?;
                if opened.path.ends_with("crash.txt") {
                    // Unwinds out of `main`: the host sees a crash, and no core dump is written.
                    std::panic::resume_unwind(Box::new("crash requested"));
                }
                let text = opened.text.unwrap_or_default();
                let answer = reply(&report(&text));
                self.documents.insert(handle, text);
                Ok(answer)
            }
            method::CHANGED => {
                let changed: ChangedParams = params(request)?;
                let text = self.documents.entry(handle).or_default();
                if let Some(whole) = changed.text {
                    *text = whole;
                }
                for change in changed.changes {
                    let inserted = change.text.unwrap_or_default();
                    text.replace_range(change.range, &inserted);
                }
                Ok(reply(&report(text)))
            }
            method::SAVED => Ok(reply(&Report::default())),
            method::CLOSED => {
                self.documents.remove(&handle);
                Ok(Reply::Value(serde_json::Value::Null))
            }
            method::HOVER => {
                let hover: HoverParams = params(request)?;
                Ok(reply(&Some(Hover {
                    text: format!("offset {}", hover.offset),
                    markdown: false,
                })))
            }
            _ => Err(Reply::Error("unknown method".into())),
        }
    }
}

impl Service for Lint {
    fn call(&mut self, _context: &mut Context<'_>, request: Incoming) -> Reply {
        self.handle(&request).unwrap_or_else(|error| error)
    }

    fn release(&mut self, handle: Handle) {
        self.documents.remove(&handle);
    }
}

fn main() -> std::io::Result<()> {
    session::serve(
        &[language::CAPABILITY, language::HOVER_CAPABILITY],
        Lint::default(),
    )
}
