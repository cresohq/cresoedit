//! Word Session: a long-lived extension that keeps text per host handle and counts its words.
//!
//! - `set-text` stores `{"text": …}` for the request's handle and returns the stored revision.
//! - `count` returns `{"words": …, "lines": …}` for that handle and checks cancellation per line.
//! - Released handles free their text.

use std::collections::HashMap;

use creso_extension_api::session::{self, Context, Handle, Incoming, Reply, Service};
use serde_json::{Value, json};

#[derive(Debug, Default)]
struct Words {
    texts: HashMap<Handle, (String, Option<u64>)>,
}

impl Service for Words {
    fn call(&mut self, context: &mut Context<'_>, request: Incoming) -> Reply {
        let Some(handle) = request.handle else {
            return Reply::Error("Open a document first".into());
        };
        match request.method.as_str() {
            "set-text" => {
                let Some(text) = request.params.get("text").and_then(Value::as_str) else {
                    return Reply::Error("Expected a text".into());
                };
                self.texts
                    .insert(handle, (text.to_owned(), request.revision));
                Reply::Value(json!({ "revision": request.revision }))
            }
            "count" => {
                let Some((text, revision)) = self.texts.get(&handle) else {
                    return Reply::Error("This document has no text yet".into());
                };
                let (mut words, mut lines) = (0, 0);
                for line in text.lines() {
                    if context.is_cancelled() {
                        return Reply::Cancelled;
                    }
                    lines += 1;
                    words += line.split_whitespace().count();
                }
                Reply::Value(json!({ "words": words, "lines": lines, "revision": revision }))
            }
            _ => Reply::Error(format!("Unknown method {}", request.method)),
        }
    }

    fn release(&mut self, handle: Handle) {
        self.texts.remove(&handle);
    }
}

fn main() -> std::io::Result<()> {
    session::serve(&["words"], Words::default())
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::io::Cursor;

    use creso_extension_api::session::{ExtensionMessage, HostMessage, VERSION};

    use super::*;

    fn request(id: u64, method: &str, params: Value) -> HostMessage {
        HostMessage::Request {
            id,
            method: method.into(),
            deadline_ms: 1000,
            handle: Some(Handle(1)),
            revision: Some(2),
            params,
        }
    }

    #[test]
    fn counts_stored_text_and_forgets_released_handles() -> Result<(), Box<dyn Error>> {
        let messages = [
            HostMessage::Hello {
                api_version: VERSION,
                purpose: "statistics".into(),
                capabilities: vec!["words".into()],
                settings: creso_extension_api::settings::Settings::new(),
            },
            request(1, "set-text", json!({"text": "Hello Rust\nworld"})),
            request(2, "count", Value::Null),
            HostMessage::Release { handle: Handle(1) },
            request(3, "count", Value::Null),
        ];
        let mut input = Vec::new();
        for message in &messages {
            input.extend(serde_json::to_vec(message)?);
            input.push(b'\n');
        }
        let mut output = Vec::new();
        session::serve_io(
            Cursor::new(input),
            &mut output,
            &["words"],
            Words::default(),
        )?;
        let replies = output
            .split(|&byte| byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(serde_json::from_slice)
            .collect::<Result<Vec<ExtensionMessage>, _>>()?;
        assert_eq!(
            replies.get(2),
            Some(&ExtensionMessage::Result {
                id: 2,
                value: json!({"words": 3, "lines": 2, "revision": 2}),
            })
        );
        assert!(matches!(
            replies.get(3),
            Some(ExtensionMessage::Error { id: 3, .. })
        ));
        Ok(())
    }
}
