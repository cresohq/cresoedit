//! A minimal CresoEdit extension: one command that answers with a message.

use std::io::Write as _;

use creso_extension_api::extension::{self, Effect, Event};

fn main() -> std::io::Result<()> {
    extension::run(|event| match event {
        Event::Command { id, selection, .. } if id == "hello" => {
            let characters = selection.map_or(0, |selection| selection.text.chars().count());
            // stderr goes to the extension's log: Settings → Extensions → this extension → Show Log.
            let _ = writeln!(
                std::io::stderr(),
                "hello ran with {characters} selected characters"
            );
            Effect::Message {
                text: format!("Hello! You selected {characters} characters."),
            }
        }
        _ => Effect::Error {
            message: "Unknown command".into(),
        },
    })
}
