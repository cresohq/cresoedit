//! Standalone Color Picker package for CresoEdit.

mod color_literals;

use std::io;

use color_literals::find_color_literals;
use creso_extension_api::color::{ColorMatch, ColorRequest, ColorResponse, MAX_MATCHES};

fn main() -> Result<(), serde_json::Error> {
    let request = serde_json::from_reader(io::stdin().lock())?;
    serde_json::to_writer(io::stdout().lock(), &respond(request))
}

fn respond(request: ColorRequest<'_>) -> ColorResponse {
    match request {
        ColorRequest::Scan { text } => ColorResponse::Matches {
            colors: find_color_literals(&text)
                .into_iter()
                .take(MAX_MATCHES)
                .map(|color| ColorMatch {
                    range: color.range,
                    rgba: [color.red, color.green, color.blue, color.alpha],
                })
                .collect(),
        },
        ColorRequest::Format {
            literal,
            rgba: [red, green, blue, alpha],
        } => {
            let text = find_color_literals(&literal)
                .into_iter()
                .find(|color| color.range == (0..literal.len()))
                .map(|color| color.format_color(red, green, blue, alpha));
            ColorResponse::Replacement { text }
        }
    }
}
