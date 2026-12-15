//! A standalone package with four commands, a status button, native dialogs and a reference
//! sidebar.

mod greeting;

use creso_extension_api::extension::{self, Effect, Event};
use creso_extension_api::protocol::{Action, Item, ItemKind, Response};

fn main() -> std::io::Result<()> {
    extension::run(handle)
}

fn handle(event: Event) -> Effect {
    match event {
        Event::Command {
            id,
            selection,
            target,
            ..
        } => match (id.as_str(), selection) {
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
                text: target.map_or_else(
                    || "Text Tools runs from its own ZIP.".into(),
                    |target| {
                        let kind = if target.is_folder { "folder" } else { "file" };
                        format!("Text Tools was opened on the {kind} {}.", target.path)
                    },
                ),
            },
            ("greet", None) => greeting::start(),
            _ => Effect::Error {
                message: "Unsupported command or missing selection".into(),
            },
        },
        Event::Answer { answer, .. } => greeting::answer(answer),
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
    use creso_extension_api::extension::{Selection, Target};

    #[test]
    fn commands_and_reference() {
        let command = |id: &str| {
            handle(Event::Command {
                id: id.into(),
                selection: Some(Selection {
                    language: "txt".into(),
                    text: "Grüße\tWelt".into(),
                }),
                target: None,
                item: None,
                file: None,
            })
        };
        assert!(
            matches!(command("uppercase"), Effect::ReplaceSelection { text } if text == "GRÜSSE\tWELT")
        );
        assert!(matches!(command("count"), Effect::Status { label } if label == "2 words"));
        let about = handle(Event::Command {
            id: "about".into(),
            selection: None,
            target: Some(Target {
                path: "/p/notes".into(),
                is_folder: true,
            }),
            item: None,
            file: None,
        });
        assert!(
            matches!(about, Effect::Message { text } if text == "Text Tools was opened on the folder /p/notes.")
        );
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
