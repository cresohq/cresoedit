//! A stateless dialog flow: pick a greeting, enter a name, see the result. Every step puts what
//! the next one needs into the dialog's token.

use creso_extension_api::dialog::{
    Answer, Button, Dialog, Field, FieldKind, Input, Level, Notification, Pick, PickItem, Response,
};
use creso_extension_api::extension::Effect;
use serde_json::{Value, json};

const GREETINGS: [(&str, &str); 3] = [("hello", "Hello"), ("hi", "Hi"), ("welcome", "Welcome")];

/// The first step: the pick list.
pub(crate) fn start() -> Effect {
    Effect::Dialog {
        dialog: Dialog::Pick(Pick {
            token: "pick".into(),
            title: "Choose a greeting".into(),
            placeholder: Some("Filter greetings…".into()),
            items: GREETINGS
                .iter()
                .map(|(id, label)| PickItem {
                    id: (*id).into(),
                    label: (*label).into(),
                    detail: None,
                })
                .collect(),
            multiple: false,
        }),
    }
}

fn form(greeting: &str, name: &str, error: Option<String>) -> Effect {
    Effect::Dialog {
        dialog: Dialog::Input(Input {
            token: format!("name:{greeting}"),
            title: "Who do you want to greet?".into(),
            fields: vec![
                Field {
                    id: "name".into(),
                    label: "Name".into(),
                    kind: FieldKind::Text {
                        placeholder: Some("Ada".into()),
                    },
                    default: Some(json!(name)),
                    error,
                },
                Field {
                    id: "loud".into(),
                    label: "Shout".into(),
                    kind: FieldKind::Checkbox,
                    default: Some(json!(false)),
                    error: None,
                },
            ],
        }),
    }
}

/// The next step after the user answered.
pub(crate) fn answer(answer: Answer) -> Effect {
    match (answer.token.split_once(':'), answer.response) {
        (_, Response::Cancelled) => Effect::None,
        (None, Response::Picked { ids }) if answer.token == "pick" => {
            ids.first().map_or(Effect::None, |id| form(id, "", None))
        }
        (Some(("name", greeting)), Response::Submitted { values }) => {
            let name = values
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if name.is_empty() {
                return form(greeting, name, Some("Enter a name".into()));
            }
            let word = GREETINGS
                .iter()
                .find(|(id, _)| *id == greeting)
                .map_or("Hello", |(_, label)| label);
            let mut text = format!("{word}, {name}!");
            if values.get("loud").and_then(Value::as_bool) == Some(true) {
                text = text.to_uppercase();
            }
            Effect::Dialog {
                dialog: Dialog::Notification(Notification {
                    token: Some("again".into()),
                    level: Level::Info,
                    text,
                    buttons: vec![Button {
                        id: "again".into(),
                        label: "Greet someone else".into(),
                    }],
                }),
            }
        }
        (None, Response::Button { .. }) if answer.token == "again" => start(),
        _ => Effect::Error {
            message: "Unexpected answer".into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn reply(token: &str, response: Response) -> Effect {
        answer(Answer {
            token: token.into(),
            response,
        })
    }

    fn dialog(effect: Effect) -> Option<Dialog> {
        match effect {
            Effect::Dialog { dialog } => dialog.validate().is_ok().then_some(dialog),
            _ => None,
        }
    }

    #[test]
    fn the_flow_passes_its_state_in_the_token() -> Result<(), &'static str> {
        assert!(matches!(dialog(start()), Some(Dialog::Pick(_))));
        let picked = reply(
            "pick",
            Response::Picked {
                ids: vec!["hi".into()],
            },
        );
        let Some(Dialog::Input(form)) = dialog(picked) else {
            return Err("expected the form");
        };
        assert_eq!(form.token, "name:hi");
        let submit = |name: &str| {
            reply(
                "name:hi",
                Response::Submitted {
                    values: BTreeMap::from([
                        ("name".to_owned(), json!(name)),
                        ("loud".to_owned(), json!(true)),
                    ]),
                },
            )
        };
        let Some(Dialog::Input(again)) = dialog(submit(" ")) else {
            return Err("expected the form with an error");
        };
        assert_eq!(
            again
                .fields
                .first()
                .and_then(|field| field.error.as_deref()),
            Some("Enter a name")
        );
        let Some(Dialog::Notification(done)) = dialog(submit("Ada")) else {
            return Err("expected the notification");
        };
        assert_eq!(done.text, "HI, ADA!");
        assert!(matches!(
            dialog(reply("again", Response::Button { id: "again".into() })),
            Some(Dialog::Pick(_))
        ));
        assert!(matches!(reply("pick", Response::Cancelled), Effect::None));
        Ok(())
    }
}
