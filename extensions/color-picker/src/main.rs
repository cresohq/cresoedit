//! Color Picker for CresoEdit: a language tool that reports color literals (`#hex`,
//! `rgb`/`rgba`, `hsl`/`hsla`) as color decorations and writes picked colors in the literal's
//! own notation.
//!
//! The manifest asks for the full text, so every change carries the inserted text. The
//! extension keeps a copy of every open file and rescans only the lines around each edit.

mod color_literals;
mod document;

use std::collections::HashMap;

use color_literals::find_color_literals;
use creso_extension_api::language::{
    self, ChangedParams, FormatColorParams, FormattedColor, OpenedParams, Report, method,
};
use creso_extension_api::session::{self, Context, Handle, Incoming, Reply, Service};
use document::Document;
use serde_json::Value;

#[derive(Debug, Default)]
struct ColorPicker {
    documents: HashMap<Handle, Document>,
}

impl ColorPicker {
    fn answer(&mut self, request: &Incoming) -> Result<Reply, String> {
        if request.method == method::FORMAT_COLOR {
            return Ok(to_reply(&format_color(&params(request)?)));
        }
        let handle = request.handle.ok_or("Expected a document handle")?;
        match request.method.as_str() {
            method::OPENED => {
                let opened: OpenedParams = params(request)?;
                let document = Document::new(opened.text.unwrap_or_default());
                let reply = to_reply(&Report::colors(document.colors()));
                self.documents.insert(handle, document);
                Ok(reply)
            }
            method::CHANGED => {
                let changed: ChangedParams = params(request)?;
                let document = self
                    .documents
                    .get_mut(&handle)
                    .ok_or("The document is not open")?;
                document.apply(changed)?;
                Ok(to_reply(&Report::colors(document.colors())))
            }
            // Saving changes no text: keep the colors already shown.
            method::SAVED => Ok(to_reply(&Report::default())),
            method::CLOSED => {
                self.documents.remove(&handle);
                Ok(Reply::Value(Value::Null))
            }
            other => Err(format!("Unknown method {other}")),
        }
    }
}

/// The picked color in the notation of the literal, or `None` when it is no color literal.
fn format_color(params: &FormatColorParams) -> Option<FormattedColor> {
    let [red, green, blue, alpha] = params.rgba;
    let literal = &params.literal;
    find_color_literals(literal)
        .into_iter()
        .find(|color| color.range == (0..literal.len()))
        .map(|color| FormattedColor {
            text: color.format_color(red, green, blue, alpha),
        })
}

fn params<T: serde::de::DeserializeOwned>(request: &Incoming) -> Result<T, String> {
    serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())
}

fn to_reply(value: &impl serde::Serialize) -> Reply {
    serde_json::to_value(value).map_or_else(|error| Reply::Error(error.to_string()), Reply::Value)
}

impl Service for ColorPicker {
    fn call(&mut self, _context: &mut Context<'_>, request: Incoming) -> Reply {
        self.answer(&request).unwrap_or_else(Reply::Error)
    }

    fn release(&mut self, handle: Handle) {
        self.documents.remove(&handle);
    }
}

fn main() -> std::io::Result<()> {
    session::serve(
        &[language::CAPABILITY, language::COLORS_CAPABILITY],
        ColorPicker::default(),
    )
}

#[cfg(test)]
mod tests;
