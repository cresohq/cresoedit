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
        dialog: Dialog::Pick(
            Pick::new(
                "pick",
                "Choose a greeting",
                GREETINGS
                    .iter()
                    .map(|(id, label)| PickItem::new(*id, *label))
                    .collect(),
            )
            .with_placeholder("Filter greetings…"),
        ),
    }
}

fn form(greeting: &str, name: &str, error: Option<String>) -> Effect {
    Effect::Dialog {
        dialog: Dialog::Input(Input::new(
            format!("name:{greeting}"),
            "Who do you want to greet?",
            vec![
                {
                    let mut field = Field::new(
                        "name",
                        "Name",
                        FieldKind::Text {
                            placeholder: Some("Ada".into()),
                        },
                    )
                    .with_default(json!(name));
                    field.error = error;
                    field
                },
                Field::new("loud", "Shout", FieldKind::Checkbox).with_default(json!(false)),
            ],
        )),
    }
}

/// The next step after the user answered.
pub(crate) fn answer(answer: Answer) -> Effect {
    match (answer.token.split_once(':'), answer.response) {
        (_, Response::Cancelled) => Effect::None,
        (None, Response::Picked { ids, .. }) if answer.token == "pick" => {
            ids.first().map_or(Effect::None, |id| form(id, "", None))
        }
        (Some(("name", greeting)), Response::Submitted { values, .. }) => {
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
                dialog: Dialog::Notification(
                    Notification::new(text)
                        .with_token("again")
                        .with_level(Level::Info)
                        .with_buttons(vec![Button::new("again", "Greet someone else")]),
                ),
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
        answer(Answer::new(token, response))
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
