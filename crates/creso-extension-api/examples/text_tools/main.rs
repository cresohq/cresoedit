//! A standalone package with five commands, a status button, native dialogs and a reference
//! sidebar.

mod greeting;

use creso_extension_api::editors::Replacement;
use creso_extension_api::extension::{self, Document, Effect, Event, Selection, Target};
use creso_extension_api::protocol::{Action, Item, ItemKind, Response};

fn main() -> std::io::Result<()> {
    extension::run(handle)
}

fn handle(event: Event) -> Effect {
    match event {
        Event::Command {
            id,
            document: Some(document),
            ..
        } if id == "sort-lines" => sort_lines(&document),
        Event::Command {
            id,
            selection,
            target,
            ..
        } => run(&id, selection, target),
        Event::Answer { answer, .. } => greeting::answer(answer),
        Event::Documents { action, .. } => reference(action),
        _ => Effect::None,
    }
}

fn run(id: &str, selection: Option<Selection>, target: Option<Target>) -> Effect {
    match (id, selection) {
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
    }
}

/// Sorts the selected lines, or every line without a selection.
fn sort_lines(document: &Document) -> Effect {
    let text = document.text.as_str();
    let selection = document.selection.clone();
    let range = if selection.is_empty() {
        0..text.len()
    } else {
        let before = text.get(..selection.start).unwrap_or_default();
        let after = text.get(selection.end..).unwrap_or_default();
        let start = before.rfind('\n').map_or(0, |index| index + 1);
        start..selection.end + after.find('\n').unwrap_or(after.len())
    };
    let block = text.get(range.clone()).unwrap_or_default();
    let body = block.strip_suffix('\n').unwrap_or(block);
    let mut lines: Vec<&str> = body.split('\n').collect();
    if lines.is_sorted() {
        return Effect::Message {
            text: "The lines are sorted already.".into(),
        };
    }
    lines.sort_unstable();
    let edit = Replacement {
        range: range.start..range.start + body.len(),
        text: lines.join("\n"),
    };
    Effect::EditDocument {
        edits: vec![edit],
        selection: None,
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

    fn sorted(text: &str, selection: std::ops::Range<usize>) -> Effect {
        handle(Event::command("sort-lines").with_document(Document {
            path: None,
            language: "txt".into(),
            text: text.into(),
            selection,
        }))
    }

    #[test]
    fn sorts_the_document_or_the_selected_lines() {
        let edit = |range, text: &str| Effect::EditDocument {
            edits: vec![Replacement {
                range,
                text: text.into(),
            }],
            selection: None,
        };
        assert_eq!(sorted("b\nc\na\n", 0..0), edit(0..5, "a\nb\nc"));
        assert_eq!(sorted("z\nc\na\nb", 3..5), edit(2..5, "a\nc"));
        assert!(matches!(sorted("a\nb", 0..0), Effect::Message { .. }));
    }

    #[test]
    fn commands_and_reference() {
        let command = |id: &str| {
            handle(Event::command(id).with_selection(Selection {
                language: "txt".into(),
                text: "Grüße\tWelt".into(),
            }))
        };
        assert!(
            matches!(command("uppercase"), Effect::ReplaceSelection { text } if text == "GRÜSSE\tWELT")
        );
        assert!(matches!(command("count"), Effect::Status { label } if label == "2 words"));
        let about = handle(Event::command("about").with_target(Target {
            path: "/p/notes".into(),
            is_folder: true,
        }));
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
