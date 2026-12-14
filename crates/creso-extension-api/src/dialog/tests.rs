use serde_json::json;

use super::*;

fn pick(items: usize) -> Pick {
    Pick {
        token: "step-1".into(),
        title: "Pick a branch".into(),
        placeholder: Some("Filter…".into()),
        items: (0..items)
            .map(|index| PickItem {
                id: format!("id-{index}"),
                label: format!("Item {index}"),
                detail: None,
            })
            .collect(),
        multiple: false,
    }
}

fn field(kind: FieldKind, default: Option<Value>) -> Field {
    Field {
        id: "f".into(),
        label: "Field".into(),
        kind,
        default,
        error: None,
    }
}

fn form(fields: Vec<Field>) -> Dialog {
    Dialog::Input(Input {
        token: "t".into(),
        title: "Settings".into(),
        fields,
    })
}

fn invalid(dialog: &Dialog, reason: &str) {
    let error = dialog.validate().err().map(|error| error.to_string());
    assert!(
        error.as_deref().is_some_and(|error| error.contains(reason)),
        "{reason}: {error:?}"
    );
}

#[test]
fn pick_lists_have_items_within_limits() {
    assert_eq!(Dialog::Pick(pick(1)).validate(), Ok(()));
    assert_eq!(Dialog::Pick(pick(MAX_ITEMS)).validate(), Ok(()));
    invalid(&Dialog::Pick(pick(0)), "1 to 1000 items");
    invalid(&Dialog::Pick(pick(MAX_ITEMS + 1)), "1 to 1000 items");
    let mut twice = pick(2);
    if let Some(item) = twice.items.get_mut(1) {
        item.id = "id-0".into();
    }
    invalid(&Dialog::Pick(twice), "used twice");
    let mut blank = pick(1);
    blank.title = " ".into();
    invalid(&Dialog::Pick(blank), "the title");
    let mut long = pick(1);
    if let Some(item) = long.items.first_mut() {
        item.detail = Some("x".repeat(MAX_DETAIL + 1));
    }
    invalid(&Dialog::Pick(long), "an item detail");
    let mut multi_line = pick(1);
    if let Some(item) = multi_line.items.first_mut() {
        item.label = "a\nb".into();
    }
    invalid(&Dialog::Pick(multi_line), "an item label");
}

#[test]
fn form_defaults_match_their_field() {
    let text = || FieldKind::Text { placeholder: None };
    let number = |min, max| FieldKind::Number { min, max };
    let choice = || FieldKind::Choice {
        options: vec!["a".into(), "b".into()],
    };
    for good in [
        field(text(), Some(json!("hi"))),
        field(FieldKind::Multiline, Some(json!("a\nb"))),
        field(number(Some(0.0), Some(10.0)), Some(json!(3))),
        field(FieldKind::Checkbox, Some(json!(true))),
        field(choice(), Some(json!("b"))),
        field(choice(), None),
    ] {
        assert_eq!(form(vec![good.clone()]).validate(), Ok(()), "{good:?}");
    }
    for bad in [
        field(text(), Some(json!(3))),
        field(text(), Some(json!("a\nb"))),
        field(number(Some(0.0), Some(10.0)), Some(json!(11))),
        field(number(None, None), Some(json!("3"))),
        field(FieldKind::Checkbox, Some(json!("yes"))),
        field(choice(), Some(json!("c"))),
    ] {
        invalid(&form(vec![bad]), "does not fit");
    }
    invalid(
        &form(vec![field(number(Some(5.0), Some(1.0)), None)]),
        "bounds",
    );
    invalid(
        &form(vec![field(FieldKind::Choice { options: vec![] }, None)]),
        "options",
    );
    invalid(&form(vec![]), "1 to 8 fields");
    invalid(
        &form((0..=MAX_FIELDS).map(|_| field(text(), None)).collect()),
        "1 to 8 fields",
    );
    invalid(
        &form(vec![field(text(), None), field(text(), None)]),
        "used twice",
    );
    let mut with_error = field(text(), None);
    with_error.error = Some("Required".into());
    assert_eq!(form(vec![with_error]).validate(), Ok(()));
}

#[test]
fn notifications_need_a_token_for_buttons() {
    let button = |id: &str| Button {
        id: id.into(),
        label: "OK".into(),
    };
    let note = |token: Option<&str>, buttons: Vec<Button>| {
        Dialog::Notification(Notification {
            token: token.map(str::to_owned),
            level: Level::Warning,
            text: "Done.\nSee the log.".into(),
            buttons,
        })
    };
    assert_eq!(note(None, vec![]).validate(), Ok(()));
    assert!(!note(None, vec![]).expects_answer());
    assert_eq!(note(Some("t"), vec![button("a")]).validate(), Ok(()));
    assert_eq!(note(Some("t"), vec![button("a")]).token(), Some("t"));
    invalid(&note(None, vec![button("a")]), "needs a token");
    invalid(
        &note(Some("t"), (0..4).map(|i| button(&i.to_string())).collect()),
        "at most 3 buttons",
    );
    invalid(
        &note(Some("t"), vec![button("a"), button("a")]),
        "used twice",
    );
    let long = Dialog::Notification(Notification {
        token: None,
        level: Level::Info,
        text: "x".repeat(MAX_TEXT + 1),
        buttons: vec![],
    });
    invalid(&long, "the text");
}

#[test]
fn dialogs_and_answers_keep_their_wire_format() -> Result<(), serde_json::Error> {
    let dialog: Dialog = serde_json::from_value(json!({
        "kind": "input",
        "token": "rename:42",
        "title": "Rename",
        "fields": [
            {"id": "name", "label": "Name", "type": "text", "default": "old"},
            {"id": "count", "label": "Count", "type": "number", "min": 1},
            {"id": "mode", "label": "Mode", "type": "choice", "options": ["a", "b"]}
        ]
    }))?;
    assert_eq!(dialog.validate(), Ok(()));
    assert_eq!(dialog.token(), Some("rename:42"));
    let answer = Answer {
        token: "rename:42".into(),
        response: Response::Submitted {
            values: BTreeMap::from([("name".to_owned(), json!("new"))]),
        },
    };
    assert_eq!(
        serde_json::to_value(&answer)?,
        json!({"token": "rename:42", "response": {"type": "submitted", "values": {"name": "new"}}})
    );
    let cancelled: Answer =
        serde_json::from_value(json!({"token": "x", "response": {"type": "cancelled"}}))?;
    assert_eq!(cancelled.response, Response::Cancelled);
    Ok(())
}
