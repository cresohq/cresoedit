//! A standalone package with three commands, a status button and a reference sidebar.

use creso_extension_api::extension::{self, Effect, Event};
use creso_extension_api::protocol::{Action, Item, ItemKind, Response};

fn main() -> std::io::Result<()> {
    extension::run(handle)
}

fn handle(event: Event) -> Effect {
    match event {
        Event::Command { id, selection } => match (id.as_str(), selection) {
            ("count", Some(selection)) => {
                let count = selection.text.split_whitespace().count();
                Effect::Status {
                    label: format!("{count} {}", if count == 1 { "word" } else { "words" }),
                }
            }
            ("uppercase", Some(selection)) => Effect::ReplaceSelection {
                text: selection.text.to_uppercase(),
            },
            ("about", None) => Effect::Message {
                text: "Text Tools runs from its own ZIP.".into(),
            },
            _ => Effect::Error {
                message: "Unsupported command or missing selection".into(),
            },
        },
        Event::Documents { action, .. } => reference(action),
    }
}

fn reference(action: Action) -> Effect {
    let response = match action {
        Action::List {
            query,
            parent,
            page,
        } => {
            let visible =
                parent.is_none() && page == 1 && "text tools guide".contains(&query.to_lowercase());
            let items = visible
                .then(|| Item {
                    id: "guide".into(),
                    label: "Text Tools Guide".into(),
                    kind: ItemKind::Document,
                })
                .into_iter()
                .collect();
            Response::List {
                items,
                has_more: false,
            }
        }
        Action::Open { id } if id == "guide" => Response::Document {
            title: "Text Tools Guide".into(),
            language: "md".into(),
            text: "# Text Tools\n\nSelect some text, then click Count words in the status bar.\n"
                .into(),
            revision: "1".into(),
        },
        Action::Save { .. } => {
            return Effect::Error {
                message: "The bundled guide is read-only.".into(),
            };
        }
        Action::Open { .. } => {
            return Effect::Error {
                message: "Unknown document".into(),
            };
        }
    };
    Effect::Documents { response }
}

#[cfg(test)]
mod tests {
    use super::*;
    use creso_extension_api::extension::Selection;

    #[test]
    fn commands_and_reference() {
        let command = |id: &str| {
            handle(Event::Command {
                id: id.into(),
                selection: Some(Selection {
                    language: "txt".into(),
                    text: "Grüße\tWelt".into(),
                }),
            })
        };
        assert!(
            matches!(command("uppercase"), Effect::ReplaceSelection { text } if text == "GRÜSSE\tWELT")
        );
        assert!(matches!(command("count"), Effect::Status { label } if label == "2 words"));
        let list = |query: &str| {
            reference(Action::List {
                parent: None,
                query: query.into(),
                page: 1,
            })
        };
        assert!(
            matches!(list("GUIDE"), Effect::Documents { response: Response::List { items, .. } } if items.len() == 1)
        );
        assert!(
            matches!(list("absent"), Effect::Documents { response: Response::List { items, .. } } if items.is_empty())
        );
    }
}
