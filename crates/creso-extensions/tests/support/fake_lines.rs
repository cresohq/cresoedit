//! A custom editor for the tests that shows one line of text per row. Editor `lines` owns its
//! file and supports recovery; editor `text` mirrors a text buffer of the host.
//!
//! `Submit` replaces the line under the cursor, `Paste` adds lines below it. Every reply to an
//! input, and every full cell, goes out in parts when it is larger than one message.

use std::collections::HashMap;

use creso_extension_api::editors::transfer::{self, Part, Receiver};
use creso_extension_api::editors::{
    self, Cell, CellText, Changed, Column, Effect, Input, InputParams, Layout, OpenParams,
    RecoveryAction, Replacement, RestoreParams, RestoreStep, Row, Rows, RowsParams, SaveParams,
    Selection, TextUpdate, Transaction, method,
};
use creso_extension_api::files;
use creso_extension_api::session::{self, Context, Handle, Incoming, Reply, Service};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// JSON above this size is sent in parts.
const WHOLE: usize = 1024 * 1024;

#[derive(Default)]
struct Document {
    path: String,
    /// `Some` for the host's text buffer: its version.
    revision: Option<u64>,
    text: String,
    undo: Vec<String>,
    redo: Vec<String>,
    /// How many undo steps led to the content on disk; `None` when undo cannot reach it.
    saved: Option<usize>,
    pending: String,
    upload: Receiver,
}

fn decode<T: DeserializeOwned>(params: serde_json::Value) -> Result<T, String> {
    serde_json::from_value(params).map_err(|e| e.to_string())
}

impl Document {
    fn open(path: String) -> Result<Self, String> {
        Ok(Self {
            text: std::fs::read_to_string(&path).map_err(|e| e.to_string())?,
            path,
            saved: Some(0),
            ..Self::default()
        })
    }

    fn dirty(&self) -> bool {
        self.revision.is_none() && self.saved != Some(self.undo.len())
    }

    fn layout(&self) -> Layout {
        let mut layout = Layout::new(self.text.lines().count() as u64, vec![Column::new("", 40)])
            .with_dirty(self.dirty())
            .with_cell_text(true)
            .with_preserve_view(true);
        if self.revision.is_none() {
            layout = layout.with_recovery_format("lines-1");
        }
        layout
    }

    fn line(&self, row: u64) -> &str {
        let row = usize::try_from(row).unwrap_or(usize::MAX);
        self.text.lines().nth(row).unwrap_or_default()
    }

    /// The bytes of line `row` without its line break.
    fn range(&self, row: u64) -> std::ops::Range<usize> {
        let row = usize::try_from(row).unwrap_or(usize::MAX);
        let start: usize = self
            .text
            .split_inclusive('\n')
            .take(row)
            .map(str::len)
            .sum();
        let line = self.text.lines().nth(row).unwrap_or_default();
        start..start + line.len()
    }

    fn edit(&mut self, input: &Input, selection: Selection) -> Result<Effect, String> {
        let row = selection.cursor.row;
        let edit = match input {
            Input::Submit { text, .. } => Replacement::new(self.range(row), text.clone()),
            Input::Paste { text, .. } => {
                let end = self.range(row).end;
                Replacement::new(end..end, format!("\n{text}"))
            }
            Input::Undo | Input::Redo => {
                let (from, to) = if *input == Input::Undo {
                    (&mut self.undo, &mut self.redo)
                } else {
                    (&mut self.redo, &mut self.undo)
                };
                let text = from.pop().ok_or("Nothing to undo")?;
                to.push(std::mem::replace(&mut self.text, text));
                return Ok(self.changed());
            }
            _ => return Err("Unknown input".into()),
        };
        if let Some(revision) = self.revision {
            return Ok(Effect::new().with_transaction(Transaction::new(revision, vec![edit])));
        }
        if self.saved.is_some_and(|saved| saved > self.undo.len()) {
            self.saved = None;
        }
        self.undo.push(self.text.clone());
        self.redo.clear();
        self.text.replace_range(edit.range, &edit.text);
        Ok(self.changed())
    }

    fn changed(&self) -> Effect {
        Effect::new()
            .with_changed(Changed::All)
            .with_dirty(self.dirty())
            .with_layout(self.layout())
    }

    fn input(&mut self, params: &InputParams) -> Result<Effect, String> {
        if params.input == Input::Copy {
            let text = self.line(params.selection.cursor.row);
            if text.len() > WHOLE
                && let Some(path) = &params.clipboard_path
            {
                std::fs::write(path, text).map_err(|e| e.to_string())?;
                return Ok(Effect::new());
            }
            return Ok(Effect::new().with_clipboard(text));
        }
        if params.input == Input::command("huge") {
            // Not sent in parts: larger than a reply may be, smaller than a line.
            return Ok(Effect::new().with_clipboard("x".repeat(3 * 1024 * 1024)));
        }
        let effect = self.edit(&params.input, params.selection)?;
        Ok(if self.revision.is_none() {
            effect.with_recovery(RecoveryAction::Record {
                context: self.undo.len().into(),
            })
        } else {
            effect
        })
    }

    fn restore(&mut self, params: RestoreParams) -> Result<Layout, String> {
        for step in params.steps {
            match step {
                RestoreStep::Edit {
                    params, context, ..
                } => {
                    self.edit(&params.input, params.selection)?;
                    if context != self.undo.len() {
                        return Err("The edits do not fit together".into());
                    }
                }
                RestoreStep::Saved { path, .. } => {
                    self.saved = Some(self.undo.len());
                    if let Some(path) = path {
                        self.path = path;
                    }
                }
                _ => return Err("Unknown step".into()),
            }
        }
        Ok(self.layout())
    }

    fn save(&mut self, params: SaveParams) -> Result<Effect, String> {
        let path = params.path.unwrap_or_else(|| self.path.clone());
        files::atomic_write(path.as_ref(), self.text.as_bytes()).map_err(|e| e.to_string())?;
        self.path = path;
        self.saved = Some(self.undo.len());
        Ok(Effect::new().with_dirty(false))
    }

    fn update(&mut self, update: TextUpdate) -> Effect {
        if update.reset {
            self.text.clear();
        }
        for edit in update.edits {
            self.text.replace_range(edit.range, &edit.text);
        }
        self.revision = Some(update.revision);
        if update.last {
            self.changed()
        } else {
            Effect::new()
        }
    }

    /// `value`, or its first part.
    fn long(&mut self, value: &impl Serialize) -> Result<Reply, String> {
        let json = serde_json::to_string(value).map_err(|e| e.to_string())?;
        if json.len() <= WHOLE {
            return Ok(Reply::encode(value));
        }
        self.pending = json;
        Ok(Reply::encode(&transfer::part(&self.pending, 0)?))
    }

    fn call(&mut self, name: &str, params: serde_json::Value) -> Result<Reply, String> {
        Ok(match name {
            method::ROWS => {
                let RowsParams { start, count, .. } = decode(params)?;
                let rows = self
                    .text
                    .lines()
                    .skip(usize::try_from(start).unwrap_or(usize::MAX))
                    // Fewer than asked for: the host asks again.
                    .take(count.min(2) as usize)
                    .map(|line| {
                        let preview = line.get(..20).unwrap_or(line);
                        Row::new(vec![CellText::plain(preview)])
                    })
                    .collect();
                Reply::encode(&Rows::new(rows))
            }
            method::INPUT => {
                let params: InputParams = decode(params)?;
                let effect = self.input(&params)?;
                if params.input == Input::command("huge") {
                    return Ok(Reply::encode(&effect));
                }
                self.long(&effect)?
            }
            method::INPUT_PART => {
                let part: Part = decode(params)?;
                let Some(json) = self.upload.push(part)? else {
                    return Ok(Reply::Value(serde_json::Value::Null));
                };
                let effect =
                    self.input(&serde_json::from_str(&json).map_err(|e| e.to_string())?)?;
                self.long(&effect)?
            }
            method::CHUNK => Reply::encode(&transfer::part(&self.pending, decode(params)?)?),
            method::CELL_TEXT => {
                let text = self.line(decode::<Cell>(params)?.row).to_owned();
                self.long(&text)?
            }
            method::SAVE => Reply::encode(&self.save(decode(params)?)?),
            method::RELOAD => {
                *self = Self::open(self.path.clone())?;
                Reply::encode(&self.layout())
            }
            method::RESTORE => Reply::encode(&self.restore(decode(params)?)?),
            method::TEXT => Reply::encode(&self.update(decode(params)?)),
            method::VIEW => {
                Reply::encode(&serde_json::to_string(&params).map_err(|e| e.to_string())?)
            }
            method::RESUME => {
                let token: String = decode(params)?;
                let (selection, top): (Selection, u64) =
                    serde_json::from_str(&token).map_err(|e| e.to_string())?;
                Reply::encode(&(Effect::new().with_selection(selection), top))
            }
            _ => return Err(format!("unknown method {name}")),
        })
    }
}

#[derive(Default)]
struct Lines {
    documents: HashMap<Handle, Document>,
}

impl Service for Lines {
    fn call(&mut self, _context: &mut Context<'_>, request: Incoming) -> Reply {
        let Some(handle) = request.handle else {
            return Reply::Error("missing handle".into());
        };
        if request.method == method::OPEN {
            let opened = decode::<OpenParams>(request.params).and_then(|open| {
                if open.editor == "text" {
                    return Ok(Document {
                        revision: Some(0),
                        ..Document::default()
                    });
                }
                Document::open(open.path)
            });
            return match opened {
                Ok(document) => {
                    let layout = document.layout();
                    self.documents.insert(handle, document);
                    Reply::encode(&layout)
                }
                Err(message) => Reply::Error(message),
            };
        }
        let Some(document) = self.documents.get_mut(&handle) else {
            return Reply::Error("unknown document".into());
        };
        document
            .call(&request.method, request.params)
            .unwrap_or_else(Reply::Error)
    }

    fn release(&mut self, handle: Handle) {
        self.documents.remove(&handle);
    }
}

fn main() -> std::io::Result<()> {
    session::serve(&[editors::CAPABILITY], Lines::default())
}
