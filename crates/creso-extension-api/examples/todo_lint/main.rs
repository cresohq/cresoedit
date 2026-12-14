//! TODO Lint: a language tool that keeps the full text of every open file and reports
//!
//! - `TODO` and `FIXME` notes as information, with the rest of the line as the message, and
//! - trailing spaces and tabs as warnings, with a quick fix that removes them.
//!
//! Hovering the text after a note shows how many notes the file has (on the note itself,
//! CresoEdit shows the problem's message instead). The manifest asks for the full text
//! (`text = "full"`), so every change carries the inserted text and the extension can apply it.
//!
//! Typing `@` (a trigger character) offers `TODO: ` and `FIXME: ` in place of the `@`, and
//! Format Document removes trailing whitespace from every line.
//!
//! Go to Definition, Find References and Rename Symbol work on words within the file, and every
//! line with a note gets a gutter flag and its note number as an inline hint (see
//! [`navigation`]).

mod navigation;

use std::collections::HashMap;

use creso_extension_api::editors::Replacement;
use creso_extension_api::language::{
    self, ChangedParams, CompleteParams, CompletionItem, Completions, Diagnostic, Fix,
    FormatParams, Formatted, Hover, HoverParams, MAX_DIAGNOSTICS, MAX_MESSAGE, OpenedParams,
    Report, Severity, method,
};
use creso_extension_api::session::{self, Context, Handle, Incoming, Reply, Service};
use serde_json::Value;

/// Notes the extension looks for.
const NOTES: [&str; 2] = ["TODO", "FIXME"];

#[derive(Debug, Default)]
struct TodoLint {
    texts: HashMap<Handle, String>,
    /// Decoration sets the user turned off.
    hidden: Vec<String>,
}

impl TodoLint {
    /// The report for `text`: problems and the decoration sets the user did not turn off.
    fn report(&self, text: &str) -> Report {
        let sets = navigation::notes(text)
            .into_iter()
            .filter(|set| !self.hidden.contains(&set.id))
            .collect();
        Report::new(check(text)).with_decorations(sets)
    }
}

impl TodoLint {
    fn answer(&mut self, request: &Incoming) -> Result<Reply, String> {
        // Completion and formatting carry everything they need, also without a handle.
        match request.method.as_str() {
            method::COMPLETE => return Ok(to_reply(&complete(&params(request)?))),
            method::FORMAT => return Ok(to_reply(&format(&params(request)?))),
            _ => {}
        }
        let handle = request.handle.ok_or("Expected a document handle")?;
        let text = self.texts.get(&handle).map_or("", String::as_str);
        match request.method.as_str() {
            method::DEFINITION => {
                return Ok(to_reply(&navigation::locate(text, &params(request)?, true)));
            }
            method::REFERENCES => {
                return Ok(to_reply(&navigation::locate(
                    text,
                    &params(request)?,
                    false,
                )));
            }
            method::RENAME => {
                let rename = params(request)?;
                return Ok(to_reply(&navigation::rename(
                    text,
                    &rename,
                    request.revision,
                )));
            }
            _ => {}
        }
        match request.method.as_str() {
            method::OPENED => {
                let opened: OpenedParams = params(request)?;
                let text = opened.text.unwrap_or_default();
                self.hidden = opened.hidden_decorations;
                let reply = to_reply(&self.report(&text));
                self.texts.insert(handle, text);
                Ok(reply)
            }
            method::CHANGED => {
                let changed: ChangedParams = params(request)?;
                let mut text = self.texts.remove(&handle).unwrap_or_default();
                let applied = apply(&mut text, changed);
                let reply = applied.map(|()| to_reply(&self.report(&text)));
                self.texts.insert(handle, text);
                reply
            }
            // Nothing new on save: keep the problems already shown.
            method::SAVED => Ok(to_reply(&Report::default())),
            method::CLOSED => {
                self.texts.remove(&handle);
                Ok(Reply::Value(Value::Null))
            }
            method::HOVER => {
                let hover: HoverParams = params(request)?;
                let text = self.texts.get(&handle).map_or("", String::as_str);
                Ok(to_reply(&hover_at(text, hover.offset)))
            }
            other => Err(format!("Unknown method {other}")),
        }
    }
}

/// Applies a change message to the stored copy of the text.
fn apply(text: &mut String, changed: ChangedParams) -> Result<(), String> {
    if let Some(whole) = changed.text {
        *text = whole;
    }
    for change in changed.changes {
        let inserted = change.text.ok_or("Expected the inserted text")?;
        if text.get(change.range.clone()).is_none() {
            return Err("A change does not fit the text".into());
        }
        text.replace_range(change.range, &inserted);
    }
    if text.len() == changed.length {
        Ok(())
    } else {
        Err("The text got out of step with the editor".into())
    }
}

/// The problems of `text`.
fn check(text: &str) -> Vec<Diagnostic> {
    let mut problems = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        notes(content, start, &mut problems);
        let trimmed = content.trim_end_matches([' ', '\t']).len();
        if trimmed < content.len() {
            let range = start + trimmed..start + content.len();
            problems.push(Diagnostic {
                range: range.clone(),
                severity: Severity::Warning,
                message: "Trailing whitespace".into(),
                code: Some("trailing-whitespace".into()),
                fixes: vec![Fix {
                    title: "Remove trailing whitespace".into(),
                    edits: vec![Replacement {
                        range,
                        text: String::new(),
                    }],
                }],
            });
        }
        start += line.len();
    }
    problems.truncate(MAX_DIAGNOSTICS);
    problems
}

/// Adds the notes of one line starting at byte `start` of the text.
fn notes(line: &str, start: usize, problems: &mut Vec<Diagnostic>) {
    for note in NOTES {
        for (at, _) in line.match_indices(note) {
            let rest = line.get(at + note.len()..).unwrap_or_default();
            let rest = rest.trim_start_matches([':', ' ']).trim_end();
            let message = if rest.is_empty() {
                format!("{note} note")
            } else {
                format!("{note}: {rest}")
            };
            problems.push(Diagnostic {
                range: start + at..start + at + note.len(),
                severity: Severity::Info,
                message: shorten(message),
                code: Some(note.to_lowercase()),
                fixes: Vec::new(),
            });
        }
    }
}

/// Cuts `message` to the longest message the host accepts, on a character boundary.
fn shorten(mut message: String) -> String {
    if message.len() > MAX_MESSAGE {
        let mut end = MAX_MESSAGE;
        while !message.is_char_boundary(end) {
            end -= 1;
        }
        message.truncate(end);
    }
    message
}

/// Note keywords for the `@` just before the cursor, replacing it.
fn complete(params: &CompleteParams) -> Option<Completions> {
    let column = params.offset.checked_sub(params.line_start)?;
    let before = params.line.get(..column)?;
    if !before.ends_with('@') {
        return None;
    }
    let at = params.offset - 1;
    let items = NOTES
        .iter()
        .map(|note| CompletionItem {
            detail: Some("Note".into()),
            insert: Some(format!("{note}: ")),
            replace: Some(at..params.offset),
            ..CompletionItem::new(*note)
        })
        .collect();
    Some(Completions { items })
}

/// The text without trailing spaces and tabs, or `None` when there are none.
fn format(params: &FormatParams) -> Option<Formatted> {
    let mut formatted = String::with_capacity(params.text.len());
    for line in params.text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        formatted.push_str(content.trim_end_matches([' ', '\t']));
        formatted.push_str(line.get(content.len()..).unwrap_or_default());
    }
    (formatted != params.text).then(|| Formatted::text(formatted))
}

/// Hover text for a line with a note under `offset`.
fn hover_at(text: &str, offset: usize) -> Option<Hover> {
    let before = text.get(..offset)?;
    let start = before.rfind('\n').map_or(0, |at| at + 1);
    let end = text
        .get(offset..)?
        .find('\n')
        .map_or(text.len(), |at| offset + at);
    let line = text.get(start..end)?;
    let total: usize = NOTES.iter().map(|note| text.matches(note).count()).sum();
    let on_note_line = NOTES.iter().any(|note| line.contains(note));
    on_note_line.then(|| Hover {
        text: format!("**{total}** notes in this file"),
        markdown: true,
    })
}

fn params<T: serde::de::DeserializeOwned>(request: &Incoming) -> Result<T, String> {
    serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())
}

fn to_reply(value: &impl serde::Serialize) -> Reply {
    serde_json::to_value(value).map_or_else(|error| Reply::Error(error.to_string()), Reply::Value)
}

impl Service for TodoLint {
    fn call(&mut self, _context: &mut Context<'_>, request: Incoming) -> Reply {
        self.answer(&request).unwrap_or_else(Reply::Error)
    }

    fn release(&mut self, handle: Handle) {
        self.texts.remove(&handle);
    }
}

fn main() -> std::io::Result<()> {
    session::serve(
        &[
            language::CAPABILITY,
            language::HOVER_CAPABILITY,
            language::COMPLETION_CAPABILITY,
            language::FORMATTING_CAPABILITY,
            language::DEFINITION_CAPABILITY,
            language::REFERENCES_CAPABILITY,
            language::RENAME_CAPABILITY,
            language::DECORATIONS_CAPABILITY,
        ],
        TodoLint::default(),
    )
}

#[cfg(test)]
mod tests;
